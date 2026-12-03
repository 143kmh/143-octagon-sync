"""Build and check a clean end-user archive from the CI-tested GUI executable."""
import gzip
from hashlib import sha256
import io
import os
from pathlib import Path
import platform
import subprocess
import tarfile
import zipfile

windows = os.name == "nt"
if platform.machine().lower() not in {"amd64", "x86_64"}:
    raise SystemExit("This packaging workflow supports x64 only")
tag = "windows" if windows else "linux"
exe = "octagon-sync.exe" if windows else "octagon-sync"
dist = Path("dist/release")
dist.mkdir(parents=True, exist_ok=True)
archive = dist / f"octagon-sync-{tag}-x64.{('zip' if windows else 'tar.gz')}"
contents = {
    exe: (Path("target/release") / exe).read_bytes(),
    "README.md": Path("README.md").read_bytes(),
    "LICENSE": Path("LICENSE").read_bytes(),
    "Cargo.lock": Path("Cargo.lock").read_bytes(),
    "BUILD.txt": (
        "Source: " + subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
        + "\nPlatform: " + platform.system() + " " + platform.machine()
        + "\nVariant: GUI and CLI\n"
        + subprocess.check_output(["rustc", "+1.100.1", "-Vv"], text=True)
    ).encode("utf-8"),
}
manifest = "".join(f"{sha256(data).hexdigest()}  {name}\n" for name, data in sorted(contents.items()))
contents["SHA256SUMS"] = manifest.encode("ascii")
if windows:
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as out:
        for name, data in sorted(contents.items()):
            pos = zipfile.ZipInfo(name)
            out.writestr(pos, data, compress_type=zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(archive) as test:
        assert sorted(test.namelist()) == sorted(contents)
        for name, data in contents.items():
            assert test.read(name) == data
else:
    with archive.open("wb") as file, gzip.GzipFile(filename="", fileobj=file, mode="wb", mtime=0) as compressed:
        with tarfile.open(mode="w", fileobj=compressed) as out:
            for name, data in sorted(contents.items()):
                entry = tarfile.TarInfo(name)
                entry.size = len(data)
                entry.mode = 0o755 if name == exe else 0o644
                out.addfile(entry, io.BytesIO(data))
    with tarfile.open(archive) as test:
        assert sorted(test.getnames()) == sorted(contents)
        assert test.getmember(exe).mode == 0o755
        for name, data in contents.items():
            member = test.extractfile(name)
            assert member is not None and member.read() == data
print(f"Verified {archive}: {sha256(archive.read_bytes()).hexdigest()}")
