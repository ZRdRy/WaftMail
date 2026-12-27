#!/usr/bin/env python3
"""Prints the entitlements a Mac app needs to sync through iCloud, if its provisioning profile allows them.

  icloud-entitlements.py PROFILE IDENTIFIER SYNC_ID > Entitlements.plist
  icloud-entitlements.py --signed-by CERTIFICATE PROFILE

SYNC_ID names the place in iCloud and the keychain group that the apps of one team share. macOS does
not open an app whose profile lacks one of its entitlements or the certificate that signed it, so a
profile that does not fit stops the packaging here. Nothing of the profile is printed when that
happens: it names the team.
"""
import plistlib
import subprocess
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path


def allows(pattern, value):
    return pattern == value or (isinstance(pattern, str) and pattern.endswith("*") and value.startswith(pattern[:-1]))


def entitlements(profile, identifier, sync, now):
    """`profile`: the decoded plist. Raises ValueError with what is wrong with it."""
    allowed = profile.get("Entitlements", {})
    team = profile["TeamIdentifier"][0]
    prefix = profile["ApplicationIdentifierPrefix"][0]
    wanted = {
        "com.apple.application-identifier": f"{prefix}.{identifier}",
        "com.apple.developer.team-identifier": team,
        "com.apple.developer.ubiquity-kvstore-identifier": f"{team}.{sync}",
        # The first group is the app's own, where macOS puts what names no group.
        "keychain-access-groups": [f"{prefix}.{identifier}", f"{prefix}.{sync}"],
    }
    if "OSX" not in profile.get("Platform", []):
        raise ValueError("it is not for the Mac")
    if allowed.get("com.apple.application-identifier") != wanted["com.apple.application-identifier"]:
        raise ValueError(f"it is not for {identifier}")
    if not allows(allowed.get("com.apple.developer.ubiquity-kvstore-identifier"), wanted["com.apple.developer.ubiquity-kvstore-identifier"]):
        raise ValueError("it lacks iCloud (key-value storage)")
    groups = allowed.get("keychain-access-groups", [])
    if not all(any(allows(pattern, group) for pattern in groups) for group in wanted["keychain-access-groups"]):
        raise ValueError("it does not allow the shared keychain group")
    # An app stops opening on the day its profile expires; those for Developer ID last 18 years.
    if profile["ExpirationDate"].replace(tzinfo=timezone.utc) < now + timedelta(days=30):
        raise ValueError("it expires within a month")
    return wanted


def check_signer(profile, certificate):
    """`certificate`: the one that signed the app, as DER. Raises ValueError if the profile lacks it."""
    if certificate not in profile.get("DeveloperCertificates", []):
        raise ValueError("it was made for another signing certificate; make it again for this one")


def read(path):
    decoded = subprocess.run(["/usr/bin/security", "cms", "-D", "-i", path], capture_output=True)
    if decoded.returncode:
        sys.exit("The provisioning profile cannot be read")
    return plistlib.loads(decoded.stdout)


if __name__ == "__main__":
    try:
        if sys.argv[1] == "--signed-by":
            certificate, path = sys.argv[2:]
            check_signer(read(path), Path(certificate).read_bytes())
        else:
            path, identifier, sync = sys.argv[1:]
            wanted = entitlements(read(path), identifier, sync, datetime.now(timezone.utc))
            sys.stdout.buffer.write(plistlib.dumps(wanted))
    except (KeyError, IndexError, ValueError) as problem:
        sys.exit(f"The provisioning profile does not fit: {problem}")
