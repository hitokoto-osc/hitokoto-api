"""Build native release pairs, preserving debug IDs before signing."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
from zipfile import ZIP_DEFLATED, ZipFile

NAME = "hitokoto-api"
WINDOWS = sys.platform == "win32"
MACOS = sys.platform == "darwin"
EXT = ".exe" if WINDOWS else ""
PDB_NAME = NAME + ".pdb"


def run(*args):
    subprocess.run(args, check=True)


def stage(target, output, stem):
    source = target / (NAME + EXT)
    binary = output / (stem + EXT)
    archive = output / f"{stem}-symbols.zip"
    shutil.copy2(source, binary)
    with ZipFile(archive, "w", compression=ZIP_DEFLATED) as symbols:
        if WINDOWS:
            # MSVC links a separate PDB. Preserve the executable's CodeView record.
            pdb = target / (NAME.replace("-", "_") + ".pdb")
            symbols.write(pdb, PDB_NAME)
        elif MACOS:
            bundle = target / (NAME + ".dSYM")
            dwarf, = (bundle / "Contents" / "Resources" / "DWARF").iterdir()
            run("strip", "-S", "-x", binary)
            # Re-sign locally after strip so arm64 can run before Developer ID signing.
            run("codesign", "--force", "--sign", "-", binary)
            ids = [subprocess.check_output(["dwarfdump", "--uuid", path]).split()[1]
                   for path in (binary, dwarf)]
            if ids[0] != ids[1]:
                raise RuntimeError("dSYM UUID mismatch")
            for path in bundle.rglob("*"):
                if path.is_file():
                    symbols.write(path, path.relative_to(target))
        else:
            debug = target / f"{stem}.debug"
            run("objcopy", "--only-keep-debug", source, debug)
            run("strip", "--strip-all", binary)
            run("objcopy", f"--add-gnu-debuglink={debug}", binary)
            symbols.write(debug, debug.name)
    subprocess.run([binary, "--version"], check=True, env=dict(os.environ, HITOKOTO_SENTRY__ENABLED="false"))
    print(f"{binary.name}: {binary.stat().st_size} bytes, symbols: {archive.stat().st_size} bytes")


def main(platform):
    output = Path("preview")
    output.mkdir(exist_ok=True)
    env = dict(os.environ, CARGO_PROFILE_RELEASE_DEBUG="1", CARGO_PROFILE_RELEASE_STRIP="none")
    if MACOS:
        env["CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO"] = "packed"
    # Stage each pair before Cargo overwrites the previous executable and symbols.
    for suffix, features in [("-telemetry", "sentry,otlp"), ("", "sentry")]:
        cmd = ["cargo", "rustc" if WINDOWS else "build", "--package", NAME, "--bin", NAME,
               "--release", "--locked", "--features", features]
        if WINDOWS:
            # Keep the builder's absolute PDB path out of the PE debug directory.
            cmd += ["--", "-C", f"link-arg=/PDBALTPATH:{PDB_NAME}"]
        subprocess.run(cmd, check=True, env=env)
        stage(Path("target/release"), output, f"{NAME}{suffix}-{platform}")


if __name__ == "__main__":
    main(sys.argv[1])
