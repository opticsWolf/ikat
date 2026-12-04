#!/usr/bin/env python3
"""Download the pinned pdfium build for one platform into ``vendor/pdfium/``.

ikat loads pdfium at run time (``src/render.rs``), so the library is not a
build dependency: this script is the dev/CI/release way to get it. Every
platform uses the same pinned release of `bblanchon/pdfium-binaries`_
(Apache-2.0/BSD-3), with the archive sha256 pinned below — bump both
together in one commit.

The archive's library file and pdfium's ``LICENSE`` land flat in the
destination directory, which is what the lookup in ``src/render.rs`` expects::

    vendor/pdfium/win-x64/pdfium.dll      vendor/pdfium/win-x64/pdfium-LICENSE
    vendor/pdfium/linux-x64/libpdfium.so vendor/pdfium/linux-x64/pdfium-LICENSE
    vendor/pdfium/linux-arm64/...  vendor/pdfium/mac-x64/...  vendor/pdfium/mac-arm64/...

The licence is renamed on the way in: a wheel carries it inside the ``ikat``
package next to ``_core``, and ``pdfium-LICENSE`` says whose it is.

Usage::

    python scripts/fetch_pdfium.py                    # this machine's platform
    python scripts/fetch_pdfium.py --platform mac-arm64
    python scripts/fetch_pdfium.py --dest python/ikat # what the wheel jobs do

Run it twice: the second run is a no-op. ``--force`` re-downloads.

.. _bblanchon/pdfium-binaries: https://github.com/bblanchon/pdfium-binaries
"""

from __future__ import annotations

import argparse
import hashlib
import platform
import shutil
import sys
import tarfile
import tempfile
import urllib.request
from pathlib import Path

# The pinned pdfium release. pdfium-render's `pdfium_latest` feature pins the
# same binding set (build 8125), so the crate and the binary agree on the API.
PDFIUM_TAG = "chromium/8125"
PDFIUM_VERSION = "158.0.8125.0"  # VERSION in the archive: MAJOR.MINOR.BUILD.PATCH
PDFIUM_REPO = "https://github.com/bblanchon/pdfium-binaries/releases/download"

# platform id -> (archive name, library file inside the archive)
PLATFORMS = {
    "win-x64": ("pdfium-win-x64.tgz", "bin/pdfium.dll"),
    "linux-x64": ("pdfium-linux-x64.tgz", "lib/libpdfium.so"),
    "linux-arm64": ("pdfium-linux-arm64.tgz", "lib/libpdfium.so"),
    "mac-x64": ("pdfium-mac-x64.tgz", "lib/libpdfium.dylib"),
    "mac-arm64": ("pdfium-mac-arm64.tgz", "lib/libpdfium.dylib"),
}

# sha256 of each archive of PDFIUM_TAG, measured once and pinned here.
SHA256 = {
    "pdfium-win-x64.tgz": "9a964261760cff52570aabf038ab346d3a5034dd8b30d0d5fe8861235d356b8b",
    "pdfium-linux-x64.tgz": "e1c3ce6e270cb5e0c20816b379ad9f2c1309972697c505f508de92bf5e7d6659",
    "pdfium-linux-arm64.tgz": "8b8818f2ec57d1b213d952ca6d7f0ffeca9d0110487d0e20ad83ba918bc92efa",
    "pdfium-mac-x64.tgz": "8a5193535b80c7215d8932f6647ae5097465b6dba2811602c21e120c2af112b0",
    "pdfium-mac-arm64.tgz": "4939bd935ac83ddc09a3a4f038bc43a19cea1660316a3667f26cb07a070e139d",
}

#: What pdfium's LICENSE is called on disk: one name, so a wheel or a release
#: zip carrying it is unambiguous next to ikat's own licences.
LICENSE_NAME = "pdfium-LICENSE"

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_ROOT = REPO_ROOT / "vendor" / "pdfium"


def current_platform() -> str:
    """This machine's platform id, in the PLATFORMS vocabulary."""
    machine = platform.machine().lower()
    if machine in ("x86_64", "amd64", "x64"):
        arch = "x64"
    elif machine in ("arm64", "aarch64"):
        arch = "arm64"
    else:
        raise SystemExit(
            f"unsupported machine '{platform.machine()}': "
            f"pick one of {', '.join(sorted(PLATFORMS))} with --platform"
        )

    if sys.platform == "win32":
        system = "win"
    elif sys.platform == "darwin":
        system = "mac"
    elif sys.platform.startswith("linux"):
        system = "linux"
    else:
        raise SystemExit(
            f"unsupported system '{sys.platform}': "
            f"pick one of {', '.join(sorted(PLATFORMS))} with --platform"
        )

    candidate = f"{system}-{arch}"
    if candidate not in PLATFORMS:
        raise SystemExit(
            f"no pinned archive for '{candidate}': "
            f"pick one of {', '.join(sorted(PLATFORMS))} with --platform"
        )
    return candidate


def archive_url(archive: str) -> str:
    return f"{PDFIUM_REPO}/{PDFIUM_TAG.replace('/', '%2F')}/{archive}"


def download(archive: str) -> bytes:
    """Fetch one archive, verifying the pinned sha256."""
    expected = SHA256[archive]
    request = urllib.request.Request(archive_url(archive), headers={"User-Agent": "ikat-fetch-pdfium"})
    with urllib.request.urlopen(request, timeout=300) as response:  # noqa: S310 - pinned https URL
        data = response.read()
    actual = hashlib.sha256(data).hexdigest()
    if actual != expected:
        raise SystemExit(
            f"{archive}: sha256 mismatch\n  expected {expected}\n  got      {actual}\n"
            f"the {PDFIUM_TAG} asset was replaced; pin the new archive in this script"
        )
    return data


def unpack(data: bytes, archive: str, library: str, dest: Path) -> Path:
    """Extract the library and LICENSE from the archive into `dest`."""
    dest.mkdir(parents=True, exist_ok=True)
    library_name = Path(library).name
    wanted = {library: library_name, "LICENSE": LICENSE_NAME}
    written = []
    with tempfile.TemporaryDirectory() as scratch:
        tarball = Path(scratch) / archive
        tarball.write_bytes(data)
        with tarfile.open(tarball, "r:gz") as tar:
            for member in tar.getmembers():
                if member.name not in wanted:
                    continue
                source = tar.extractfile(member)
                if source is None:
                    continue
                target = dest / wanted[member.name]
                with open(target, "wb") as handle:
                    shutil.copyfileobj(source, handle)
                written.append(target)
    if library_name not in [path.name for path in written]:
        raise SystemExit(f"{archive}: no {library} inside")
    return dest / library_name


def already_there(library_path: Path) -> bool:
    return library_path.is_file() and library_path.stat().st_size > 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--platform",
        choices=sorted(PLATFORMS),
        help="target platform (default: this machine)",
    )
    parser.add_argument(
        "--dest",
        type=Path,
        help="destination directory (default: vendor/pdfium/<platform>)",
    )
    parser.add_argument("--force", action="store_true", help="re-download even if present")
    args = parser.parse_args(argv)

    target = args.platform or current_platform()
    archive, library = PLATFORMS[target]
    dest = args.dest if args.dest is not None else DEFAULT_ROOT / target
    library_path = dest / Path(library).name

    if not args.force and already_there(library_path):
        print(f"pdfium {PDFIUM_TAG}: {library_path} already present")
        return 0

    print(f"pdfium {PDFIUM_TAG} ({PDFIUM_VERSION}) -> {library_path}")
    data = download(archive)
    unpack(data, archive, library, dest)
    licence = dest / LICENSE_NAME
    if not licence.is_file():
        print(f"warning: {archive} carried no LICENSE", file=sys.stderr)
    size_mb = library_path.stat().st_size / (1024 * 1024)
    print(f"wrote {library_path} ({size_mb:.1f} MB) and {licence.name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
