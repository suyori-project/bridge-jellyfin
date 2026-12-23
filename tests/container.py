"""Exercise the release image with a TLS Public API fixture and a real Jellyfin client."""

import base64
import http.client
import os
import secrets
import select
import socket
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

ENGINE = os.environ.get("CONTAINER_RUNTIME", "docker")
ISOLATION = [
    "--network",
    "host",
    "--read-only",
    "--cap-drop=ALL",
    "--security-opt=no-new-privileges",
]


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def certificates(folder):
    def openssl(*args):
        run("openssl", *args, cwd=folder, stderr=subprocess.DEVNULL)

    def keypair(name, *extra):
        openssl(
            "req",
            "-new",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-nodes",
            "-keyout",
            f"{name}.key",
            "-subj",
            f"/CN={name}",
            *extra,
        )

    keypair(
        "ca",
        "-x509",
        "-days",
        "1",
        "-addext",
        "basicConstraints=critical,CA:TRUE",
        "-addext",
        "keyUsage=critical,keyCertSign,cRLSign",
        "-addext",
        "subjectKeyIdentifier=hash",
        "-out",
        "ca.crt",
    )
    keypair("server", "-out", "server.csr")
    (folder / "extensions").write_text(
        "subjectAltName=IP:127.0.0.1\n"
        "basicConstraints=critical,CA:FALSE\n"
        "keyUsage=critical,digitalSignature\n"
        "extendedKeyUsage=serverAuth\n"
        "subjectKeyIdentifier=hash\n"
        "authorityKeyIdentifier=keyid,issuer\n"
    )
    openssl(
        "x509",
        "-req",
        "-CA",
        "ca.crt",
        "-CAkey",
        "ca.key",
        "-CAcreateserial",
        "-days",
        "1",
        "-in",
        "server.csr",
        "-extfile",
        "extensions",
        "-out",
        "server.crt",
    )
    (folder / "ticket").write_bytes(base64.b64encode(secrets.token_bytes(32)))


def build(folder):
    certificates(folder)
    run(ENGINE, "build", "--iidfile", folder / "bridge", ".")
    run(
        ENGINE,
        "build",
        "--iidfile",
        folder / "client",
        "-f",
        "tests/client.Dockerfile",
        "tests",
    )
    run(
        "cargo",
        "test",
        "--locked",
        "--test",
        "integration",
        "--",
        "--ignored",
        "--exact",
        "conformance::jellyfin_client",
        "--nocapture",
        env=dict(os.environ, JELLYFIN_TEST_DIR=str(folder)),
    )


def expect_health(port, expected):
    for _ in range(80):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=2)
        try:
            connection.request("GET", "/healthz")
            if connection.getresponse().status == expected:
                return
        except OSError:
            pass
        finally:
            connection.close()
        time.sleep(0.25)
    raise RuntimeError(f"Bridge health failed to reach {expected}")


@contextmanager
def bridge(name, base, trusted):
    trust = ["-e", "SUYORI_CORE_CA_FILE=file:///run/ca.crt"] if trusted else []
    run(
        ENGINE,
        "run",
        "-d",
        "--name",
        name,
        *ISOLATION,
        *trust,
        *base,
        stdout=subprocess.DEVNULL,
    )
    try:
        yield
    finally:
        run(ENGINE, "rm", "-f", name, stdout=subprocess.DEVNULL)


def probe(folder, core):
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    address = f"127.0.0.1:{port}"
    origin = f"http://{address}"
    name = f"jellyfin-test-{secrets.token_hex(6)}"
    for mount in ("ticket", "ca.crt", "session"):
        # Distroless runtime is non-root. The parent directory stays mode 0700.
        (folder / mount).chmod(0o444)
    base = [
        "-v",
        f"{folder}/ticket:/run/ticket:ro",
        "-v",
        f"{folder}/ca.crt:/run/ca.crt:ro",
        "-e",
        "SUYORI_JELLYFIN_KEY_FILE=file:///run/ticket",
        "-e",
        "RUST_LOG=trace",
        "-e",
        f"SUYORI_CORE_API_URL={core}",
        "-e",
        f"SUYORI_BRIDGE_PUBLIC_URL={origin}",
        "-e",
        f"SUYORI_LISTEN_ADDR={address}",
        (folder / "bridge").read_text().strip(),
    ]
    with bridge(name, base, False):
        expect_health(port, 503)
    print("Untrusted TLS rejected", flush=True)
    with bridge(name, base, True):
        expect_health(port, 200)
        command = [
            ENGINE,
            "run",
            "--rm",
            "-i",
            "--name",
            f"{name}-client",
            *ISOLATION,
            "-v",
            f"{folder}/session:/run/test-session:ro",
            "-v",
            f"{folder}/ca.crt:/run/ca.crt:ro",
            (folder / "client").read_text().strip(),
            origin,
            "/run/ca.crt",
        ]
        client = subprocess.Popen(
            command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )
        try:
            ready, _, _ = select.select([client.stdout], [], [], 45)
            if not ready or client.stdout.readline().strip() != "restart":
                raise RuntimeError("Jellyfin client failed before restart")
            run(ENGINE, "restart", name, stdout=subprocess.DEVNULL)
            expect_health(port, 200)
            client.communicate(input="continue\n", timeout=45)
            if client.returncode:
                raise RuntimeError("Jellyfin client failed after restart")
        finally:
            if client.poll() is None:
                subprocess.run(
                    [ENGINE, "rm", "-f", f"{name}-client"],
                    stdout=subprocess.DEVNULL,
                    check=False,
                )
                client.wait(timeout=10)
        logs = subprocess.check_output([ENGINE, "logs", name], stderr=subprocess.STDOUT)
        for secret in [
            (folder / "session").read_bytes(),
            (folder / "ticket").read_bytes(),
            b"ApiKey=",
            b"MediaSourceId=",
        ]:
            if secret in logs:
                raise RuntimeError("Credential or request URL present in logs")
    print(
        "Jellyfin client passed login, paging, playback, restart, subtitles, stop and logout"
    )


if __name__ == "__main__":
    if sys.argv[1:2] == ["probe"]:
        probe(Path(os.environ["JELLYFIN_TEST_DIR"]), sys.argv[2])
    else:
        with tempfile.TemporaryDirectory() as work:
            build(Path(work))
