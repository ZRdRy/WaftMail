"""The entitlements for iCloud, made from the profiles of a team that does not exist."""
import importlib.util
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path

spec = importlib.util.spec_from_file_location("icloud_entitlements", Path(__file__).with_name("icloud-entitlements.py"))
icloud = importlib.util.module_from_spec(spec)
spec.loader.exec_module(icloud)

NOW = datetime(2027, 1, 15, tzinfo=timezone.utc)


def profile(allowed=None, **changes):
    """A Developer ID profile with iCloud; `allowed` changes what it allows, `None` takes it out."""
    entitlements = {
        "com.apple.application-identifier": "TEAM123456.app.waftmail.desktop",
        "com.apple.developer.team-identifier": "TEAM123456",
        "com.apple.developer.ubiquity-kvstore-identifier": "TEAM123456.*",
        "keychain-access-groups": ["TEAM123456.*"],
        **(allowed or {}),
    }
    return {
        "TeamIdentifier": ["TEAM123456"],
        "ApplicationIdentifierPrefix": ["TEAM123456"],
        "Platform": ["OSX"],
        # As plistlib reads dates: without a zone, in UTC.
        "ExpirationDate": datetime(2044, 1, 1),
        "Entitlements": {name: value for name, value in entitlements.items() if value is not None},
        **changes,
    }


def made_from(profile):
    return icloud.entitlements(profile, "app.waftmail.desktop", "app.waftmail.sync", NOW)


class ICloudEntitlements(unittest.TestCase):
    def test_a_profile_that_fits(self):
        self.assertEqual(
            made_from(profile()),
            {
                "com.apple.application-identifier": "TEAM123456.app.waftmail.desktop",
                "com.apple.developer.team-identifier": "TEAM123456",
                "com.apple.developer.ubiquity-kvstore-identifier": "TEAM123456.app.waftmail.sync",
                "keychain-access-groups": ["TEAM123456.app.waftmail.desktop", "TEAM123456.app.waftmail.sync"],
            },
        )

    def test_profiles_the_app_would_not_open_with(self):
        soon = (NOW + timedelta(days=5)).replace(tzinfo=None)
        store, groups = "com.apple.developer.ubiquity-kvstore-identifier", "keychain-access-groups"
        for problem, bad in {
            "not for the Mac": profile(Platform=["iOS"]),
            "not for app.waftmail.desktop": profile({"com.apple.application-identifier": "TEAM123456.app.example"}),
            "lacks iCloud": profile({store: None}),
            "key-value storage": profile({store: "TEAM123456.app.example"}),
            "shared keychain group": profile({groups: ["TEAM123456.app.waftmail.desktop"]}),
            "expires within a month": profile(ExpirationDate=soon),
        }.items():
            with self.subTest(problem), self.assertRaisesRegex(ValueError, problem) as raised:
                made_from(bad)
            self.assertNotIn("TEAM123456", str(raised.exception))

    def test_the_certificate_that_signed_the_app(self):
        made_for = profile(DeveloperCertificates=[b"the old one", b"the new one"])
        icloud.check_signer(made_for, b"the new one")
        for bad in (made_for, profile()):
            with self.assertRaisesRegex(ValueError, "another signing certificate"):
                icloud.check_signer(bad, b"a renewed one")


if __name__ == "__main__":
    unittest.main()
