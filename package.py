#!/usr/bin/env python3
"""Build every Aero Ruby plug-in and collect the .wasm files for EffectCraft.

Runs `cargo build --release --target wasm32-unknown-unknown --workspace`, then copies every
`target/wasm32-unknown-unknown/release/r_*.wasm` into `dist/Aero-Ruby/`. That folder is a bundle:
install it in EffectCraft with `effect.plugins.install {"folder": "dist/Aero-Ruby"}`.

    python3 package.py                # build, then package
    python3 package.py --skip-build   # package what is already built
"""

import argparse
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
TARGET = "wasm32-unknown-unknown"
RELEASE_DIR = ROOT / "target" / TARGET / "release"
DIST_DIR = ROOT / "dist" / "Aero-Ruby"


def build() -> None:
    command = ["cargo", "build", "--release", "--target", TARGET, "--workspace"]
    print("+ " + " ".join(command), flush=True)
    subprocess.run(command, cwd=ROOT, check=True)


def package() -> list[Path]:
    binaries = sorted(RELEASE_DIR.glob("r_*.wasm"))
    if not binaries:
        sys.exit(f"error: no r_*.wasm found in {RELEASE_DIR}")

    DIST_DIR.mkdir(parents=True, exist_ok=True)
    # An effect that was renamed or removed must not linger in the bundle.
    for stale in DIST_DIR.glob("*.wasm"):
        stale.unlink()

    copied = []
    for binary in binaries:
        destination = DIST_DIR / binary.name
        shutil.copy2(binary, destination)
        copied.append(destination)
    return copied


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--skip-build", action="store_true", help="package the binaries already in target/ without running cargo")
    args = parser.parse_args()

    try:
        if not args.skip_build:
            build()
    except FileNotFoundError:
        sys.exit("error: cargo was not found on PATH")
    except subprocess.CalledProcessError as error:
        sys.exit(f"error: cargo build failed with exit code {error.returncode}")

    copied = package()
    print(f"Packaged {len(copied)} plug-in(s) into {DIST_DIR.relative_to(ROOT)}/")
    for path in copied:
        print(f"  {path.name}  ({path.stat().st_size / 1024:.1f} KiB)")


if __name__ == "__main__":
    main()
