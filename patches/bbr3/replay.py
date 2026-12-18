"""Replay the BBRv3 series from the Quinn commit pinned in Cargo.toml."""

import argparse
import os
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SOURCE = Path("src/bbr3")
SERIES = (
    "0001-port-to-quinn-congestions.patch",
    "0002-loss-exemption-and-probe-attribution.patch",
    "0003-bbr3-lfn.patch",
)


def baseline(quinn, target):
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    deps = manifest["dependencies"]
    rev = manifest["package"]["metadata"]["bbr3"]["upstream-rev"]
    version = deps["quinn-proto"]["version"]
    if version != deps["quinn"]["version"] or not version.startswith("="):
        raise SystemExit("wind-quinn and wind-quinn-proto must pin the same exact version")
    if len(rev) != 40 or f"-{rev[:7]}." not in version:
        raise SystemExit(f"BBRv3 upstream-rev does not match wind-quinn {version}")
    print(f"Quinn {rev}", flush=True)
    target.mkdir(parents=True)
    for name in ("mod.rs", "max_filter.rs", "LICENSE-MIT"):
        path = name if name == "LICENSE-MIT" else f"quinn-proto/src/congestion/bbr3/{name}"
        blob = subprocess.check_output(["git", "-C", quinn, "show", f"{rev}:{path}"])
        (target / name).write_bytes(blob)
    subprocess.run(
        ["rustfmt", "+nightly", "--config-path", ROOT / "rustfmt.toml", target / "mod.rs"],
        check=True,
    )


def files(directory):
    return {
        p.relative_to(directory): p.read_bytes().replace(b"\r\n", b"\n")
        for p in directory.rglob("*") if p.is_file()
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("quinn", type=Path, help="local Quinn repository containing the pinned commit")
    parser.add_argument("--output", type=Path, help="export to a new directory instead of checking")
    parser.add_argument("--through", type=int, choices=range(len(SERIES) + 1), default=len(SERIES))
    args = parser.parse_args()
    if not args.output and args.through != len(SERIES):
        parser.error("partial replay requires --output")
    if args.output and args.output.exists():
        parser.error("--output must be a new directory")

    with tempfile.TemporaryDirectory() as tmp:
        target = Path(tmp) / SOURCE
        baseline(args.quinn, target)
        # A temporary directory can be inside the checkout. Git would then
        # interpret paths relative to the parent repository and skip hunks.
        env = dict(os.environ, GIT_CEILING_DIRECTORIES=str(Path(tmp).resolve().parent))
        for patch in SERIES[:args.through]:
            print(f"Applying {patch}", flush=True)
            subprocess.run(["git", "apply", "--no-index", HERE / patch], cwd=tmp, env=env, check=True)
        if args.output:
            shutil.copytree(Path(tmp), args.output)
            return
        replayed, checked_in = files(target), files(ROOT / SOURCE)
        changed = [str(p) for p in sorted(replayed.keys() | checked_in.keys())
                   if replayed.get(p) != checked_in.get(p)]
        if changed:
            raise SystemExit("BBRv3 replay mismatch: " + ", ".join(changed))
        print(f"All {len(replayed)} BBRv3 files match")


if __name__ == "__main__":
    main()
