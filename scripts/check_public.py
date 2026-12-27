#!/usr/bin/env python3
"""Check the Git index or a built executable. Never print matched content."""

import argparse
import re
import subprocess
import sys
from pathlib import Path


LOCAL_PATH = re.compile(rb"/(?:[U]sers/[^/\x00\r\n]+/|(?:private/)?[v]ar/folders/)")
CREDENTIAL = re.compile(
    rb"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----|"
    rb"(?:gh[pousr]_|github_pat_)[a-zA-Z0-9_]{30,}|"
    rb"AKIA[A-Z0-9]{16}|xox[baprs]-[A-Za-z0-9-]{20,}|"
    rb"https?://[^\s/:]+:[^\s/@]+@"
)
LOCAL_FILE = re.compile(
    r"(^|/)(\.env(\..+)?|\.DS_Store|\.dashboard|\.verification|\.git|"
    r"karabiner(-transaction)?\.json|studio-v\d+\.json|"
    r".*\.(app|zip|dmg|pkg|p12|pfx|p8|key|der|pem|cer|keychain(-db)?|"
    r"mobileprovision|provisionprofile|log))(/|$)|^(build|target|validation|work|outputs|dist)/",
    re.IGNORECASE,
)


def check_index():
    index = subprocess.check_output(["git", "ls-files", "--stage", "-z"])
    count = failures = 0
    for entry in index.split(b"\0"):
        if not entry:
            continue
        attributes, path = entry.split(b"\t", 1)
        mode, oid, stage = attributes.split()
        count += 1
        if stage != b"0" or mode not in (b"100644", b"100755"):
            problem = "unmerged entry, symlink or submodule"
        elif LOCAL_FILE.search(path.decode("utf-8", errors="replace")):
            problem = "local artifact"
        else:
            data = subprocess.check_output(["git", "cat-file", "blob", oid])
            if LOCAL_PATH.search(data):
                problem = "absolute macOS user path"
            elif CREDENTIAL.search(data):
                problem = "possible credential"
            else:
                continue
        failures += 1
        print(f"Index entry {count} failed ({problem}).", file=sys.stderr)
    print(f"Checked {count} Git index entries. Findings: {failures}.")
    return 1 if failures or not count else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, help="only check for embedded local paths")
    args = parser.parse_args()
    if args.binary:
        if LOCAL_PATH.search(args.binary.read_bytes()):
            print("The executable contains a local macOS path.", file=sys.stderr)
            return 1
        print("No local macOS user paths detected in the executable.")
        return 0
    return check_index()


if __name__ == "__main__":
    sys.exit(main())
