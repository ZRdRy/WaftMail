"""Verify one private GPUI build in place, without exporting the signed payloads."""

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


TARGETS = {
    "aarch64-apple-darwin": (["Waft_{version}_aarch64.dmg"], "Waft.app.tar.gz"),
    "x86_64-apple-darwin": (["Waft_{version}_x64.dmg"], "Waft_x64.app.tar.gz"),
    "x86_64-pc-windows-msvc": ([], "Waft_{version}_x64-setup.exe"),
    "x86_64-unknown-linux-gnu": (["Waft_{version}_amd64.deb", "Waft_{version}_amd64.AppImage"], None),
}


def digest(path, hasher):
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            hasher.update(block)
    return hasher.digest()


# The bundler's Node runtime provides Ed25519 on all runners. The signed messages
# match waftmail-core's updater.rs and the trusted fields in prepare-desktop-release.py.
VERIFY = """
const { createPublicKey, verify } = require("node:crypto")
const [raw, hash, signature, comment, globalSignature] =
    JSON.parse(require("node:fs").readFileSync(0, "utf8")).map(s => Buffer.from(s, "base64"))
const key = createPublicKey({
    format: "jwk", key: { kty: "OKP", crv: "Ed25519", x: raw.toString("base64url") }
})
if (!verify(null, hash, key, signature) ||
    !verify(null, Buffer.concat([signature, comment]), key, globalSignature)) process.exit(1)
"""


def verify_signature(asset: Path, version: str, public_key: Path):
    """Check a Tauri .sig against the decoded .pub and the exact asset bytes."""
    pub = public_key.read_bytes().splitlines()
    encoded = asset.with_name(asset.name + ".sig").read_bytes().strip()
    lines = base64.b64decode(encoded, validate=True).splitlines()
    if (len(pub) != 2 or not pub[0].startswith(b"untrusted comment: ")
            or len(lines) != 4 or not lines[0].startswith(b"untrusted comment: ")
            or not lines[2].startswith(b"trusted comment: ")):
        raise ValueError("invalid minisign key or signature format")
    key = base64.b64decode(pub[1], validate=True)
    packet = base64.b64decode(lines[1], validate=True)
    signature = base64.b64decode(lines[3], validate=True)
    if (len(key) != 42 or key[:2] != b"Ed" or len(packet) != 74 or packet[:2] != b"ED"
            or packet[2:10] != key[2:10] or len(signature) != 64):
        raise ValueError("unexpected signature format or key identifier")
    comment = lines[2][len(b"trusted comment: "):]
    fields = comment.decode("utf-8").split("\t")
    for name, expected in (("version:", version), ("file:", asset.name)):
        if [field for field in fields if field.startswith(name)] != [name + expected]:
            raise ValueError("signature is for another version or file")
    parts = (key[10:], digest(asset, hashlib.blake2b()), packet[10:], comment, signature)
    result = subprocess.run(
        ["node", "--input-type=commonjs", "-e", VERIFY],
        input=json.dumps([base64.b64encode(part).decode("ascii") for part in parts]).encode("ascii"),
        capture_output=True, timeout=30,
    )
    if result.returncode:
        raise ValueError("Ed25519 verification of the update or trusted comment failed")


def verify_candidate(target, directory, version):
    installers, updater = TARGETS[target]
    expected = {name.format(version=version) for name in installers}
    if updater:
        updater = updater.format(version=version)
        expected.update((updater, updater + ".sig"))
    files = list(directory.iterdir())
    if ({p.name for p in files} != expected | {"SHA256SUMS.txt"}
            or any(p.is_symlink() or not p.is_file() or not p.stat().st_size for p in files)):
        raise ValueError("missing, empty, unexpected or non-regular package output")
    hashes = {name: digest(directory / name, hashlib.sha256()).hex() for name in sorted(expected)}
    lines = (directory / "SHA256SUMS.txt").read_text(encoding="ascii").splitlines()
    # sha256sum may mark binary mode with an asterisk on Windows.
    actual = {line.replace(" *", "  ", 1) for line in lines}
    if len(lines) != len(hashes) or actual != {f"{h}  {name}" for name, h in hashes.items()}:
        raise ValueError("package manifest or SHA-256 mismatch")
    if updater:
        with tempfile.TemporaryDirectory() as folder:
            public_key = Path(folder) / "updater.pub"
            key = os.getenv("WAFT_UPDATER_PUBLIC_KEY", "").strip()
            public_key.write_bytes(base64.b64decode(key, validate=True))
            verify_signature(directory / updater, version, public_key)
        print(f"{target} {version} updater signature verified")
    for name, value in hashes.items():
        print(f"SHA256 {value}  {name}")


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--target", required=True, choices=TARGETS)
    cli.add_argument("--directory", required=True, type=Path)
    cli.add_argument("--version", required=True)
    args = cli.parse_args()
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", args.version):
        cli.error("expected MAJOR.MINOR.PATCH")
    try:
        verify_candidate(args.target, args.directory, args.version)
    except (OSError, UnicodeError, subprocess.SubprocessError):
        cli.exit(1, "Candidate verification failed while reading files or running Node.\n")
    except ValueError as error:
        cli.exit(1, f"Candidate verification failed: {error}\n")


if __name__ == "__main__":
    main()
