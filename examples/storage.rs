//! Offline size and losslessness experiment. Never decode untrusted input here.
//! The ordered UTXO snapshot stays external. A u32 per live row selects its opening.
use kaspa_script_patterns::suggest_state;
use kaspa_txscript::pay_to_script_hash_script as lock;
use silverscript_lang::compiler::compile_to_sil_abi_artifact as compile;
use std::{collections::BTreeMap, env, fs};

type Code<'a> = (&'a [u8], &'a [u8]);
const SHARED: u32 = 1 << 31;

fn number(n: usize) -> u32 {
    let n = u32::try_from(n).unwrap();
    assert!(n < SHARED);
    n
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend(number(bytes.len()).to_le_bytes());
    out.extend(bytes);
}

fn split(script: &[u8]) -> Option<(Code<'_>, &[u8])> {
    let span = suggest_state(script)?.encoded;
    Some(((&script[..span.start], &script[span.end..]), &script[span]))
}

// Exact duplicates share an opening in both modes. Only byte equality counts.
// No schema, compiler, actor names, or covenant IDs enter the packing decision.
fn encode(live: &[&[u8]], share: bool) -> Vec<u8> {
    let mut ids = BTreeMap::new();
    for &script in live {
        ids.insert(script, 0);
    }
    let mut counts = BTreeMap::new();
    if share {
        for script in ids.keys() {
            if let Some((key, _)) = split(script) {
                *counts.entry(key).or_insert(0usize) += 1;
            }
        }
    }
    // Dictionary entries have two length fields. Sharing adds a u32 per
    // distinct opening. Keep a whole script whenever cheaper or tied.
    counts.retain(|(before, after), n| (*n - 1) * (before.len() + after.len()) > 8 + 4 * *n);
    let mut out = Vec::new();
    out.extend(number(counts.len()).to_le_bytes());
    let mut dictionary = BTreeMap::new();
    for (i, &key) in counts.keys().enumerate() {
        dictionary.insert(key, number(i));
        put(&mut out, key.0);
        put(&mut out, key.1);
    }
    out.extend(number(ids.len()).to_le_bytes());
    for (i, (&script, id)) in ids.iter_mut().enumerate() {
        *id = number(i);
        if !dictionary.is_empty()
            && let Some((key, body)) = split(script)
            && let Some(index) = dictionary.get(&key)
        {
            out.extend((SHARED | *index).to_le_bytes());
            put(&mut out, body);
        } else {
            put(&mut out, script);
        }
    }
    out.extend(number(live.len()).to_le_bytes());
    for script in live {
        out.extend(ids[script].to_le_bytes());
    }
    out
}

fn take_u32(input: &mut &[u8]) -> u32 {
    u32::from_le_bytes(input.split_off(..4).unwrap().try_into().unwrap())
}
fn take_blob<'a>(input: &mut &'a [u8]) -> &'a [u8] {
    let n = take_u32(input) as usize;
    input.split_off(..n).unwrap()
}

fn verify(mut input: &[u8], live: &[&[u8]]) -> (usize, usize) {
    let dictionary: Vec<_> = (0..take_u32(&mut input))
        .map(|_| (take_blob(&mut input), take_blob(&mut input)))
        .collect();
    let scripts: Vec<_> = (0..take_u32(&mut input))
        .map(|_| {
            let word = take_u32(&mut input);
            if word & SHARED == 0 {
                input.split_off(..word as usize).unwrap().to_vec()
            } else {
                let (before, after) = dictionary[(word ^ SHARED) as usize];
                [before, take_blob(&mut input), after].concat()
            }
        })
        .collect();
    assert_eq!(take_u32(&mut input) as usize, live.len());
    for &expected in live {
        let script = &scripts[take_u32(&mut input) as usize];
        assert_eq!(lock(script), lock(expected));
        assert_eq!(script, expected);
    }
    assert!(input.is_empty());
    (scripts.len(), dictionary.len())
}

// The diagnostic can export both encodings for comparison with a general compressor.
fn compare(label: &str, live: &[&[u8]], dir: Option<&std::path::Path>) {
    let exact = encode(live, false);
    let packed = encode(live, true);
    let (locks, templates) = verify(&packed, live);
    assert_eq!(verify(&exact, live), (locks, 0));
    assert!(packed.len() <= exact.len());
    println!(
        "{label:18} {:5} {locks:5} {templates:5} {:9} {:9}",
        live.len(),
        exact.len(),
        packed.len()
    );
    if let Some(dir) = dir {
        fs::write(dir.join(format!("{label}.exact")), exact).unwrap();
        fs::write(dir.join(format!("{label}.packed")), packed).unwrap();
    }
}

// Deterministic, varied fixture bytes. These are not keys.
fn sample(mut n: u64) -> Vec<u8> {
    (0..32)
        .map(|_| {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1);
            (n >> 56) as u8
        })
        .collect()
}

fn main() {
    let mut args = env::args_os().skip(1);
    let account = fs::read_to_string(args.next().expect("Account.sil")).unwrap();
    let vault = fs::read_to_string(args.next().expect("Vault.sil")).unwrap();
    let export = args.next().map(std::path::PathBuf::from);
    if let Some(path) = &export {
        fs::create_dir(path).expect("provide a fresh directory for exports");
    }
    let run = |name: &str, live: &[&[u8]]| compare(name, live, export.as_deref());
    let mut accounts = Vec::new();
    let mut vaults = Vec::new();
    const N: usize = 128;
    for n in 1..=N as u64 {
        let a = compile(&account, &[sample(n).into()]).unwrap();
        accounts.push(a.contracts["Account"].compiled.bytecode.clone());
        let v = compile(
            &vault,
            &[
                vec![0x31u8; 32].into(),
                sample(n + N as u64).into(),
                100_000_000i64.into(),
            ],
        )
        .unwrap();
        vaults.push(v.contracts["Vault"].compiled.bytecode.clone());
    }

    println!("case                live locks  dict     exact    packed");
    for (name, scripts) in [("account", &accounts), ("vault", &vaults)] {
        for distinct in [1, 2, 16, N] {
            let live: Vec<_> = scripts[..distinct]
                .iter()
                .map(Vec::as_slice)
                .cycle()
                .take(N)
                .collect();
            run(&format!("{name}-{distinct}"), &live);
        }
    }

    // Synthetic turnover across two code versions, one old reference lingers.
    use kaspa_txscript::opcodes::codes::{OpData32, OpDrop};
    let variant = |bytes: &[u8], tag: u64| [bytes, &[OpData32], &sample(tag), &[OpDrop]].concat();
    let mut next: Vec<_> = vaults.iter().map(|v| variant(v, 900)).collect();
    for old in [N - 1, N / 2, 1, 0] {
        let mixed: Vec<_> = vaults[..old]
            .iter()
            .chain(&next[old..])
            .map(Vec::as_slice)
            .collect();
        run(&format!("old-{old}"), &mixed);
    }
    for (i, v) in vaults.iter().enumerate() {
        next[i] = variant(v, 1000 + i as u64);
    }
    run(
        "unique-code",
        &next.iter().map(Vec::as_slice).collect::<Vec<_>>(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaspa_txscript::opcodes::codes::{OpFalse, OpFromAltStack, OpToAltStack, OpTrue};
    #[test]
    fn repeats_and_unrecognized_scripts_stay_whole() {
        let a = [OpToAltStack, OpTrue, OpFromAltStack, OpTrue];
        let b = [OpToAltStack, OpFalse, OpFromAltStack, OpTrue];
        let live: &[&[u8]] = &[&a, &a, &b, &[OpTrue]];
        let packed = encode(live, true);
        assert_eq!(packed, encode(live, false));
        assert_eq!(verify(&packed, live), (3, 0));
    }
    #[test]
    fn only_exact_code_is_shared_and_last_reference_keeps_it_alive() {
        let mut a = vec![OpToAltStack, OpTrue, OpFromAltStack];
        a.extend([OpTrue; 64]);
        let mut b = a.clone();
        b[1] = OpFalse;
        let mut c = b.clone();
        c.push(OpTrue);
        let live: &[&[u8]] = &[&a, &b, &a, &c];
        let packed = encode(live, true);
        assert!(packed.len() < encode(live, false).len());
        assert_eq!(verify(&packed, live), (3, 1));
        let tail = &live[2..];
        assert_eq!(verify(&encode(tail, true), tail), (2, 0));
        assert_eq!(verify(&encode(&[], true), &[]), (0, 0));
    }
}
