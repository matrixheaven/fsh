"""Builder only. Never invoked by setup or a user's shell."""

import hashlib
import io
import json
import os
from urllib.request import urlopen
from zipfile import ZipFile


def stage(root):
    cache = root / "target/upstream"
    cache.mkdir(exist_ok=True)
    for command, row in json.loads((root / "upstream.json").read_text("utf8")).items():
        url = row["url"]
        path = cache / url.split("/")[-1]
        if path.exists():
            data = path.read_bytes()
        elif os.getenv("FSH_BUILD_OFFLINE") == "1":
            raise FileNotFoundError(path)
        else:
            if not url.startswith("https://github.com/"):
                raise ValueError(url)
            with urlopen(url, timeout=90) as response:
                data = response.read(16 << 20)
        if hashlib.sha256(data).hexdigest() != row["archive"]:
            raise ValueError("bad upstream archive: " + str(path))
        if not path.exists():
            path.write_bytes(data)
        with ZipFile(io.BytesIO(data)) as archive:
            image = archive.read(row["member"])
            license_path = row["member"].rsplit("/", 1)[0] + "/LICENSE-MIT"
            notice = archive.read(license_path).replace(b"\r\n", b"\n").strip()
            if (
                notice
                != (root / row["notice"]).read_bytes().replace(b"\r\n", b"\n").strip()
            ):
                raise ValueError("license mismatch: " + command)
        if hashlib.sha256(image).hexdigest() != row["sha256"]:
            raise ValueError("bad upstream executable: " + command)
        output = root / "target/release" / (command + ".exe")
        output.write_bytes(image)
