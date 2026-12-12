"""Release the winvski tools: GitHub releases, then the signed catalog the manager reads.

Run from the repo root, on Windows, after `cargo build --release --workspace`:

    python tools/release.py            # dry run: what would be released, and the manifest it would write
    python tools/release.py --publish  # create missing releases, write + sign site/manifest.json

Each tool is released under its own tag, `<tool>-v<version>` (version from its Cargo.toml), with `<tool>.exe`
attached. A tool whose tag already exists is left alone and keeps its manifest entry. The manifest is signed locally
with tools/winvski-sign (the key stays in %USERPROFILE%\\.winvski\\signing.key) and verified against the public key
built into the manager. Commit and push site/manifest.json(.sig) afterwards; the Pages workflow deploys it.

Needs: gh (logged in), cargo, git. Pushes nothing itself except the tags `gh release create` makes.
"""

import datetime
import hashlib
import json
import pathlib
import re
import subprocess
import sys

REPO = "szydlovski/winvski"
SITE = "https://szydlovski.github.io/winvski/"
MANIFEST = pathlib.Path("site/manifest.json")

# id, tagline (shown in the manager), needs admin, site page
TOOLS = [
    ("winvski", "Installs, updates and launches the winvski tools", False, ""),
    ("rustree", "Disk space treemap that reads the NTFS MFT directly", True, "rustree/"),
    ("portkilla", "Find and kill whatever is holding a port", True, "portkilla/"),
    ("depsterminator", "Find and delete node_modules, target and other build folders", True, "depsterminator/"),
]


def run(*cmd, check=True):
    return subprocess.run(cmd, check=check, capture_output=True, text=True, encoding="utf-8")


def version(tool):
    toml = pathlib.Path(f"apps/{tool}/Cargo.toml").read_text(encoding="utf-8")
    return re.search(r'^version\s*=\s*"([^"]+)"', toml, re.M)[1]


def released(tag):
    return run("gh", "release", "view", tag, "--repo", REPO, check=False).returncode == 0


def notes(tool, ver, tagline, admin, page):
    return (
        f"{tagline}.\n\n"
        f"One exe, nothing to install. Windows 11, x64. {'Asks for admin at launch.' if admin else 'Runs without admin.'}\n\n"
        f"- Download `{tool}.exe` below and run it, or install it from the "
        f"[winvski manager]({SITE}), which checks the download's sha256 against the signed catalog.\n"
        f"- About {tool}: {SITE}{page}\n\n"
        f"The exe isn't code-signed yet, so SmartScreen may warn the first time: More info → Run anyway.\n"
    )


def main():
    publish = "--publish" in sys.argv
    if publish and run("git", "status", "--porcelain").stdout.strip():
        sys.exit("working tree is not clean: commit first, so every release tag points at what was built")
    head = run("git", "rev-parse", "HEAD").stdout.strip()
    old = {a["id"]: a for a in json.loads(MANIFEST.read_text(encoding="utf-8"))["apps"]} if MANIFEST.exists() else {}
    today = datetime.date.today().isoformat()
    apps = []
    for tool, tagline, admin, page in TOOLS:
        ver, exe = version(tool), pathlib.Path(f"target/release/{tool}.exe")
        tag = f"{tool}-v{ver}"
        if released(tag):
            if tool not in old or old[tool]["latest"]["version"] != ver:
                sys.exit(f"{tag} is released but site/manifest.json has no entry for it; fix the manifest by hand")
            print(f"{tag}: already released, keeping its manifest entry")
            apps.append(old[tool])
            continue
        if not exe.exists():
            sys.exit(f"{exe} is missing: run cargo build --release --workspace first")
        data = exe.read_bytes()
        built = run("powershell", "-NoProfile", "-Command", f"(Get-Item '{exe}').VersionInfo.ProductVersion").stdout.strip()
        if built != ver:
            sys.exit(f"{exe} says {built!r} but Cargo.toml says {ver}: rebuild")
        entry = {
            "id": tool,
            "name": tool,
            "tagline": tagline,
            "admin": admin,
            "kind": "app",
            "latest": {
                "version": ver,
                "date": today,
                "url": f"https://github.com/{REPO}/releases/download/{tag}/{tool}.exe",
                "sha256": hashlib.sha256(data).hexdigest(),
                "size": len(data),
                "notes": SITE + page,
            },
        }
        apps.append(entry)
        print(f"{tag}: {'releasing' if publish else 'would release'} {exe} ({len(data):,} bytes)")
        if publish:
            run("gh", "release", "create", tag, str(exe), "--repo", REPO, "--target", head,
                "--title", f"{tool} {ver}", "--notes", notes(tool, ver, tagline, admin, page))

    manifest = json.dumps({"schema": 1, "generated": datetime.datetime.now(datetime.timezone.utc)
                           .strftime("%Y-%m-%dT%H:%M:%SZ"), "apps": apps}, indent=2) + "\n"
    if not publish:
        print(manifest)
        return
    MANIFEST.write_bytes(manifest.encode("utf-8"))  # signed byte for byte: no newline translation
    sign = ["cargo", "run", "-q", "--release", "--manifest-path", "tools/winvski-sign/Cargo.toml", "--"]
    subprocess.run(sign + ["sign", str(MANIFEST)], check=True)
    subprocess.run(sign + ["verify", str(MANIFEST), "--pub", "apps/winvski/keys/manifest.pub"], check=True)
    print("wrote and verified site/manifest.json(.sig): commit and push them")


if __name__ == "__main__":
    main()
