"""Render a single GitHub release from a complete checkout and local git-cliff."""
import argparse
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
REPO = "https://github.com/hitokoto-osc/hitokoto-api"
STABLE = re.compile(r"v([0-9]+)\.([0-9]+)\.([0-9]+)")
PREVIEW = re.compile(r"rust-preview-(v[0-9]+\.[0-9]+\.[0-9]+)-[1-9][0-9]*")


def run(*args):
    return subprocess.check_output(args, cwd=ROOT, encoding="utf-8").strip()


def version(tag):
    preview = PREVIEW.fullmatch(tag)
    match = STABLE.fullmatch(preview[1] if preview else tag)
    if not match:
        raise ValueError(f"Invalid release tag {tag}")
    return tuple(map(int, match.groups()))


def previous_stable(tag):
    # Only consider stable ancestors. A preview cannot consume part of a
    # stable release, and an unrelated release branch cannot become its base.
    current = version(tag)
    tags = run("git", "tag", "--merged", f"refs/tags/{tag}^", "--list", "v*")
    candidates = [t for t in tags.splitlines() if STABLE.fullmatch(t) and version(t) < current]
    if not candidates:
        raise ValueError(f"No earlier stable release for {tag}. Fetch full history and tags.")
    return max(candidates, key=version)


def render(tag, signing):
    if not signing.strip():
        raise ValueError("Missing signing result")
    base = previous_stable(tag)
    changes = run(
        "git-cliff", "--offline", "--no-exec", "--config", "cliff.toml",
        f"refs/tags/{base}..refs/tags/{tag}",
    )
    notice = ROOT / "docs" / "release-notes" / f"{tag}.md"
    intro = notice.read_text(encoding="utf-8").strip() if notice.is_file() else ""
    parts = [intro] if intro else []

    parts.append(f"## Changelog for {tag}")
    if changes:
        parts.append(changes)
    parts.append(f"[Compare {base} with {tag}]({REPO}/compare/{base}...{tag})")
    parts.append("## Downloads and signatures")
    parts.append(
        "Choose Linux or macOS (x64 or arm64) or Windows (x64). "
        "Verify the file against `SHA256SUMS` and make it executable on Unix."
    )
    if version(tag) >= (3, 1, 0):
        parts.append(
            "Use the standard build unless you need OTLP tracing (`-telemetry-`). "
            "Keep the matching symbols ZIP."
        )
        if "HITOKOTO_SENTRY__ENABLED=false" not in intro:
            parts.append(
                f"[Sentry error reporting]({REPO}/blob/{tag}/docs/observability.md) "
                "is on by default. Set `HITOKOTO_SENTRY__ENABLED=false` to disable it."
            )
    parts.append(signing.strip())
    return "\n\n".join(parts) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("--signing", required=True, help="Verified signing result from packaging")
    args = parser.parse_args()
    sys.stdout.buffer.write(render(args.tag, args.signing).encode("utf-8"))
