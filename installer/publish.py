"""Publishes a build to the Alo site: the Download for Windows installer, and the update Alo fetches by itself.

Run by the GitHub build:  python installer/publish.py <version>
Needs ALO_SERVER_URL and ALO_UPLOAD_TOKEN (the Worker's UPLOAD_TOKEN secret).

Uploads dist/Alo-Setup.exe, then dist/Alo-Update.exe as Alo-Update-<version>.exe, and only then
latest.json, so a PC never sees a version whose file isn't there yet.
"""
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request

PART = 90 * 1024 * 1024  # under the Worker's 100 MB request limit


KEY = os.path.expanduser(os.environ.get("ALO_SIGNING_KEY", "~/.alo-signing-key.pem"))


def sign(channel: str, version: str, update: dict) -> str:
    """Alo only installs updates signed with this key, which never goes to the server. Make one with
    `openssl genpkey -algorithm ed25519 -out ~/.alo-signing-key.pem` (and back it up: without it no PC
    can be updated again); its public half is built into the app (ALO_UPDATE_PUBKEY in updater.rs)."""
    text = f"alo-update-v1\n{channel}\n{version}\n{update['file']}\n{update['sha256']}"
    with tempfile.NamedTemporaryFile() as f:
        f.write(text.encode())
        f.flush()
        return subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", KEY, "-in", f.name],
                              check=True, capture_output=True).stdout.hex()


class Site:
    def __init__(self) -> None:
        self.base = os.environ["ALO_SERVER_URL"].rstrip("/") + "/upload/"
        self.token = os.environ["ALO_UPLOAD_TOKEN"]

    def post(self, step: str, name: str, data: bytes = b"", **params) -> dict:
        query = urllib.parse.urlencode({"name": name, **params})
        for attempt in range(5):
            try:
                req = urllib.request.Request(f"{self.base}{step}?{query}", data=data, method="POST",
                                             headers={"X-Upload-Token": self.token, "User-Agent": "alo-build"})
                with urllib.request.urlopen(req, timeout=600) as r:
                    return json.load(r)
            except Exception as e:  # network blips: wait and send the same piece again
                if attempt == 4:
                    raise
                print(f"  {step} failed ({e}), retrying", flush=True)
                time.sleep(5 * (attempt + 1))
        raise AssertionError

    def upload(self, path: str, name: str) -> dict:
        size = os.path.getsize(path)
        digest = hashlib.sha256()
        upload = self.post("start", name)["id"]
        parts = []
        with open(path, "rb") as f:
            while chunk := f.read(PART):
                digest.update(chunk)
                n = len(parts) + 1
                p = self.post("part", name, chunk, id=upload, n=n)
                parts.append({"partNumber": p["partNumber"], "etag": p["etag"]})
                print(f"  {name}: part {n} of {-(-size // PART)} sent", flush=True)
        done = self.post("done", name, json.dumps(parts).encode(), id=upload)
        if done["size"] != size:
            sys.exit(f"{name}: uploaded {done['size']} bytes but the file is {size}")
        print(f"Published {name} ({size:,} bytes)", flush=True)
        return {"file": name, "size": size, "sha256": digest.hexdigest()}


def main(version: str, dist: str = "dist", kind: str = "inno") -> None:
    if not os.path.exists(KEY):
        sys.exit(f"No signing key at {KEY}: Alo would refuse this update. See sign() in this file.")
    site = Site()
    if kind == "mac":
        # the Mac: the disk image people download, the app bundle Alo updates itself from
        setup = site.upload(os.path.join(dist, "Alo-Mac.dmg"), "Alo-Mac.dmg")
        update = site.upload(os.path.join(dist, "Alo-Mac.app.tar.gz"), f"Alo-Update-{version}.tar.gz")
        latest = {"version": version, "setup": setup, "update": update,
                  "published": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
        latest["signature"] = sign("latest-mac.json", version, update)
        site.post("put", "latest-mac.json", json.dumps(latest).encode())
        print(f"latest-mac.json now says {version}")
        return
    setup = site.upload(os.path.join(dist, "Alo-Setup.exe"), "Alo-Setup.exe")
    update = site.upload(os.path.join(dist, "Alo-Update.exe"), f"Alo-Update-{version}.exe")
    if kind == "nsis":
        update["args"] = ["/S"]   # the Tauri (NSIS) installer; the Python app's Inno one uses its defaults
    latest = {"version": version, "setup": setup, "update": update,
              "published": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
    latest["signature"] = sign("latest.json", version, update)
    site.post("put", "latest.json", json.dumps(latest).encode())
    print(f"latest.json now says {version}")


if __name__ == "__main__":
    main(*sys.argv[1:])
