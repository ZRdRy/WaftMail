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
    subprocess.run(args, check=True, timeout=45, stdout=subprocess.DEVNULL)


def remove_mac_fixture(security, system, root, ca):
    # remove-trusted-cert can stall in a GUI on hosted macOS. Remove only the
    # generated issuer from the current admin trust list, retaining every other
    # entry. Do not change authorization settings or install a prebuilt list.
    digest = ca.fingerprint(hashes.SHA256()).hex().upper()
    key = ca.fingerprint(hashes.SHA1()).hex().upper()

    def export(name):
        path = root.parent / name
        run("/usr/bin/security", "trust-settings-export", "-d", path)
        return plistlib.loads(path.read_bytes())

    try:
        current = export("active.plist")
        entries = current["trustList"]
        if key not in entries:
            raise RuntimeError("Test issuer missing from active admin settings")
        if current != export("confirmed.plist"):
            raise RuntimeError("Concurrent change in the hosted trust settings")
        del entries[key]
        path = root.parent / "restored.plist"
        path.write_bytes(plistlib.dumps(current))
        run(*security, "trust-settings-import", "-d", path)
    finally:
        run(*security, "delete-certificate", "-Z", digest, system)
    hashes_out = subprocess.check_output([*security, "find-certificate", "-a", "-Z", system],
                                         text=True, timeout=45)
    if digest in hashes_out.upper():
        raise RuntimeError("Fixture certificate remained in the system keychain")
    # Supply the issuer explicitly, so losing only its keychain record cannot
    # disguise lingering trust. Test this same chain before the first login.
    status = subprocess.run(mac_verify(root), capture_output=True, timeout=45)
    reason = (status.stderr + status.stdout).lower()
    if status.returncode <= 0 or not any(marker in reason for marker in
                                          (b"not_trusted", b"not trusted", b"untrusted", b"trust is denied")):
        raise RuntimeError(f"Could not confirm rejection of the removed fixture trust (status={status.returncode})")
    print("Mac fixture certificate removed and the same TLS chain rejected", flush=True)


def mac_verify(root):
    return ["/usr/bin/security", "verify-cert", "-L", "-p", "ssl", "-s", "127.0.0.1",
            "-c", root.parent / "leaf.crt", "-c", root]


@contextmanager
def trust(root, ca):
    if sys.platform == "darwin":
        system = "/Library/Keychains/System.keychain"
        security = ["sudo", "-n", "/usr/bin/security"]
        run(*security, "add-trusted-cert", "-d", "-r", "trustRoot", "-p", "ssl",
            "-s", "127.0.0.1", "-k", system, root)
        try:
            run(*mac_verify(root))
            yield
        finally:
            remove_mac_fixture(security, system, root, ca)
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
