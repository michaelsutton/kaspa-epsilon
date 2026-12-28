"""Read-only TN14 chain-change sample. Counts only. Requires protoc and HTTP/2 curl."""
import argparse
import json
from pathlib import Path
import re
import struct
import subprocess
import time

URL = "http://127.0.0.1:16210/protowire.RPC/MessageStream"
LIMIT = 4 * 1024 * 1024


def rpc(directory, request, name):
    def proto(op, message, data):
        return subprocess.check_output(
            ["protoc", "-I", str(directory), f"--{op}=protowire.Kaspad{message}", "messages.proto"],
            input=data, timeout=4,
        )
    payload = proto("encode", "Request", request.encode())
    data = subprocess.check_output(
        ["curl", "-q", "--noproxy", "*", "-fsS", "--max-time", "5", "--max-filesize", str(LIMIT),
         "--http2-prior-knowledge", "--data-binary", "@-", "-H", "content-type: application/grpc",
         "-H", "te: trailers", URL],
        input=struct.pack(">BI", 0, len(payload)) + payload, timeout=7,
    )
    if len(data) < 5 or struct.unpack(">BI", data[:5]) != (0, len(data)-5):
        raise ValueError("expected a single uncompressed gRPC message")
    text = proto("decode", "Response", data[5:]).decode()
    if name + " {" not in text or "error {" in text:
        raise ValueError("unexpected RPC response")
    return text, len(data)


def start(directory):
    dag, _ = rpc(directory, "getBlockDagInfoRequest {}", "getBlockDagInfoResponse")
    sink = re.search(r'\bsink: "([a-f0-9]{64})"', dag)
    if 'networkName: "kaspa-testnet-14"' not in dag or not sink:
        raise ValueError("expected TN14 and a sink")
    return sink[1]


def step(directory, cursor, include_ids):
    mode = "true" if include_ids else "false"
    request = 'getVirtualChainFromBlockRequest { startHash: "' + cursor + '" includeAcceptedTransactionIds: ' + mode + ' }'
    text, size = rpc(directory, request, "getVirtualChainFromBlockResponse")
    added = re.findall(r'\baddedChainBlockHashes: "([a-f0-9]{64})"', text)
    removed = re.findall(r'\bremovedChainBlockHashes: "([a-f0-9]{64})"', text)
    groups = re.findall(r'\bacceptingBlockHash: "([a-f0-9]{64})"', text)
    if (include_ids and added != groups) or (removed and removed[0] != cursor):
        raise ValueError("inconsistent chain response")
    counts = dict(added=len(added), removed=len(removed),
                  accepted_ids=text.count("acceptedTransactionIds: ") if include_ids else None, frame_bytes=size)
    if added:
        return added[-1], counts
    if removed:
        # We have no common ancestor in this response. Flag discontinuity explicitly.
        counts["reset"] = True
        return start(directory), counts
    return cursor, counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("proto", type=Path, help="directory with matching messages.proto and rpc.proto")
    parser.add_argument("--samples", default=1, type=int)
    parser.add_argument("--interval", default=30, type=int)
    parser.add_argument("--headers-only", action="store_true", help="count selected path hashes without requesting IDs")
    args = parser.parse_args()
    if not (1 <= args.samples <= 480 and 5 <= args.interval <= 600):
        parser.error("use 1..480 samples and a 5..600 second interval")
    cursor = start(args.proto)
    include_ids = not args.headers_only
    failures = 0
    for i in range(args.samples):
        if i or args.samples > 1:
            time.sleep(args.interval)
        t = time.monotonic()
        try:
            try:
                cursor, info = step(args.proto, cursor, include_ids)
            except subprocess.CalledProcessError as error:
                if not include_ids or error.returncode != 63:
                    raise
                # Drop optional evidence after a size refusal. Never substitute a zero count.
                include_ids = False
                cursor, info = step(args.proto, cursor, include_ids)
                info["ids_over_limit"] = True
            failures = 0
        except (ValueError, subprocess.SubprocessError) as error:
            info = dict(error=type(error).__name__)
            failures += 1
        print(json.dumps(dict(sample=i, unix=int(time.time()), ms=round(1000*(time.monotonic()-t)), **info)), flush=True)
        if failures >= 3:
            raise SystemExit("three consecutive sample failures")


if __name__ == "__main__":
    main()
