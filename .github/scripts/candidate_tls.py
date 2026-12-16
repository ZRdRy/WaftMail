"""One disposable TLS identity for the hosted IMAP fixture on IPv4 loopback."""

from contextlib import contextmanager
from datetime import datetime, timedelta, timezone
from ipaddress import ip_address
import os
from pathlib import Path
import plistlib
import ssl
import subprocess
import sys
import tempfile

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa


def certificates(folder):
    # Only the server's private key ever touches disk. The issuer is discarded
    # before any trust is configured and can only sign this short-lived leaf.
    now = datetime.now(timezone.utc)
    ca_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    server_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    issuer = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME,
                                           f"Waft IMAP fixture {os.urandom(8).hex()}")])

    def builder(name, key, ca):
        return (x509.CertificateBuilder().issuer_name(issuer).subject_name(name)
                .public_key(key.public_key()).serial_number(x509.random_serial_number())
                .not_valid_before(now - timedelta(minutes=5))
                .not_valid_after(now + timedelta(hours=1))
                .add_extension(x509.BasicConstraints(ca, 0 if ca else None), critical=True)
                .add_extension(x509.KeyUsage(not ca, False, not ca, False, False, ca, ca,
                                             False, False), critical=True)
                .add_extension(x509.SubjectKeyIdentifier.from_public_key(key.public_key()), False)
                .add_extension(x509.AuthorityKeyIdentifier.from_issuer_public_key(ca_key.public_key()), False))

    ca = builder(issuer, ca_key, True).sign(ca_key, hashes.SHA256())
    subject = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, "127.0.0.1")])
    leaf = (builder(subject, server_key, False)
            .add_extension(x509.SubjectAlternativeName([x509.IPAddress(ip_address("127.0.0.1"))]), False)
            .add_extension(x509.ExtendedKeyUsage([x509.ExtendedKeyUsageOID.SERVER_AUTH]), False)
            .sign(ca_key, hashes.SHA256()))

    pem = serialization.Encoding.PEM
    root = folder / "issuer.crt"
    root.write_bytes(ca.public_bytes(pem))
    (folder / "leaf.crt").write_bytes(leaf.public_bytes(pem))
    server = folder / "server.pem"
    server.write_bytes(leaf.public_bytes(pem) + server_key.private_bytes(
        pem, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    if sys.platform != "win32":
        # Both versions support IMAP providers using TLS 1.2 suites available
        # only in the platform TLS stack. No client trust checks are disabled.
        context.maximum_version = ssl.TLSVersion.TLSv1_2
        context.set_ciphers("ECDHE-RSA-AES128-SHA256:ECDHE-RSA-AES256-SHA384")
    context.load_cert_chain(server)
    server.unlink()
    return context, root, ca


def run(*args):
    subprocess.run(args, check=True, timeout=45, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)


def mac_installed(security, system, digest):
    inventory = subprocess.check_output([*security, "find-certificate", "-a", "-Z", system],
                                        text=True, timeout=45, stdin=subprocess.DEVNULL)
    return digest in inventory.upper()


def remove_mac_fixture(security, system, root, ca, original):
    # Removing the keychain item alone leaves a live administrator trust grant
    # on hosted macOS. Restore the system policy for just this generated issuer
    # before deleting it. No whole-domain imports or authorization changes.
    digest = ca.fingerprint(hashes.SHA256()).hex().upper()
    key = ca.fingerprint(hashes.SHA1()).hex().upper()
    try:
        run(*security, "add-trusted-cert", "-d", "-r", "unspecified", "-p", "ssl",
            "-s", "127.0.0.1", "-k", system, root)
    finally:
        if mac_installed(security, system, digest):
            run(*security, "delete-certificate", "-Z", digest, system)
        present = mac_installed(security, system, digest)
        after = subprocess.run(mac_verify(root), capture_output=True, timeout=45,
                               stdin=subprocess.DEVNULL).returncode
        print(f"Mac fixture cleanup: certificate_present={present} before={original} after={after}", flush=True)
    if present or original != after:
        raise RuntimeError("Mac fixture certificate or trust still present")
    settings = root.parent / "after.plist"
    run("/usr/bin/security", "trust-settings-export", "-d", settings)
    records = plistlib.loads(settings.read_bytes())["trustList"]
    if key in records:
        # An empty constraint list would trust a root. Require the explicit
        # kSecTrustSettingsResultUnspecified value and no allowed errors.
        rules = records[key]["trustSettings"]
        if not rules or any(rule.get("kSecTrustSettingsResult") != 4 or
                            "kSecTrustSettingsAllowedError" in rule for rule in rules):
            raise RuntimeError("Unexpected trust constraints after restoring system policy")
    print(f"Mac fixture certificate removed and the same TLS chain rejected, default policy record={key in records}",
          flush=True)


def mac_verify_status(root):
    status = subprocess.run(mac_verify(root), capture_output=True, timeout=45, stdin=subprocess.DEVNULL)
    if status.returncode <= 0:
        raise RuntimeError("Expected the disposable TLS chain to be rejected")
    return status.returncode


def mac_verify(root):
    return ["/usr/bin/security", "verify-cert", "-L", "-p", "ssl", "-s", "127.0.0.1",
            "-c", root.parent / "leaf.crt", "-c", root]


@contextmanager
def trust(root, ca):
    if sys.platform == "darwin":
        system = "/Library/Keychains/System.keychain"
        security = ["sudo", "-n", "/usr/bin/security"]
        digest = ca.fingerprint(hashes.SHA256()).hex().upper()
        original = mac_verify_status(root)
        run(*security, "add-trusted-cert", "-d", "-r", "trustRoot", "-p", "ssl",
            "-s", "127.0.0.1", "-k", system, root)
        try:
            if not mac_installed(security, system, digest):
                raise RuntimeError("Missing generated issuer in the system keychain")
            run(*mac_verify(root))
            yield
        finally:
            remove_mac_fixture(security, system, root, ca, original)
    elif sys.platform == "win32":
        # The same disposable machine store as test-windows-mail-tls.ps1.
        # SHA-1 is the Windows store lookup thumbprint, not the signing algorithm.
        thumbprint = ca.fingerprint(hashes.SHA1()).hex()
        run("certutil.exe", "-addstore", "Root", root)
        try:
            yield
        finally:
            run("certutil.exe", "-delstore", "Root", thumbprint)
    elif sys.platform == "linux":
        previous = os.environ.get("SSL_CERT_FILE")
        os.environ["SSL_CERT_FILE"] = str(root)
        try:
            yield
        finally:
            if previous is None:
                del os.environ["SSL_CERT_FILE"]
            else:
                os.environ["SSL_CERT_FILE"] = previous
    else:
        raise RuntimeError("No fixture trust backend for this platform")


@contextmanager
def loopback_tls():
    if (os.getenv("GITHUB_ACTIONS") != "true" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted"
            or os.getenv("GITHUB_REPOSITORY") != "peng2132/WaftMail"
            or not os.getenv("RUNNER_TEMP")
            or any(os.getenv(k) for k in ("GH_TOKEN", "GITHUB_TOKEN", "APPLE_CERTIFICATE",
                                         "APPLE_CERTIFICATE_PASSWORD", "APPLE_PASSWORD",
                                         "TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD"))):
        raise RuntimeError("Use an isolated GitHub-hosted VM step without signing or GitHub tokens")
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as folder:
        context, root, ca = certificates(Path(folder))
        with trust(root, ca):
            print("Local IMAP fixture trust ready", flush=True)
            yield context
    print("Local IMAP fixture trust removed", flush=True)
