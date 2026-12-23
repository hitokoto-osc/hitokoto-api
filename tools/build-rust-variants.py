"""Stage standard and OTLP native builds without replacing the standard binary."""

import argparse
from pathlib import Path
import os
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--debug", action="store_true", help="use the dev profile for CI")
    args = parser.parse_args()
    profile = "debug" if args.debug else "release"
    target = ROOT / "target"
    output = target / "variants" / profile
    output.mkdir(parents=True, exist_ok=True)
    ext = ".exe" if os.name == "nt" else ""
    # Build standard last so local commands using target/<profile> stay opt-in.
    for suffix, features in [("-otlp", ["--features", "otlp"]), ("", [])]:
        cmd = ["cargo", "build", "--locked", "--target-dir", str(target), *features]
        if not args.debug:
            cmd.append("--release")
        subprocess.run(cmd, cwd=ROOT, check=True)
        path = output / f"hitokoto-api{suffix}{ext}"
        shutil.copy2(target / profile / f"hitokoto-api{ext}", path)
        subprocess.run([path, "--version"], cwd=ROOT, check=True)
        print(f"{path.name} {path.stat().st_size} bytes", flush=True)


if __name__ == "__main__":
    main()
