"""Build subpath assets from the verified LuminalShine 26.12.0 portable ZIP."""

import argparse
import hashlib
import re
from pathlib import Path
from zipfile import ZipFile


ARCHIVE_HASH = "3ca6cfdb2c9f95f123bf607293372cbf7de223a8f8aab32a3b2326b9807c053d"
ARCHIVE_WEB = "LuminalShine/assets/web/"
ENTRY_SCRIPT = "assets/index-bc3a9467.js"
ROUTER_BASE = 'history:Ht("/")'
ORIGIN_PATH = re.compile(r"""(["'`])(/(?:api|assets|images|covers)(?=/))""")


def prepare(archive_path: Path, output: Path) -> None:
    with archive_path.open("rb") as archive_file:
        if hashlib.file_digest(archive_file, "sha256").hexdigest() != ARCHIVE_HASH:
            raise ValueError("Expected the official 26.12.0 x64 portable archive.")
        archive_file.seek(0)
        with ZipFile(archive_file) as archive:
            entry = archive.read(ARCHIVE_WEB + ENTRY_SCRIPT).decode("utf-8")
            if entry.count(ROUTER_BASE) != 1:
                raise ValueError("The expected router base was not found exactly once.")
            output.mkdir(parents=True, exist_ok=False)
            for member in archive.infolist():
                if member.is_dir() or not member.filename.startswith(ARCHIVE_WEB):
                    continue
                relative = Path(member.filename.removeprefix(ARCHIVE_WEB))
                if relative.is_absolute() or relative.drive or ".." in relative.parts:
                    raise ValueError("Unexpected archive path.")
                target = output / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                data = archive.read(member)
                if target.suffix in {".js", ".css", ".html"}:
                    source = ORIGIN_PATH.sub(r"\1/luminal\2", data.decode("utf-8"))
                    if relative.as_posix() == ENTRY_SCRIPT:
                        source = source.replace(ROUTER_BASE, 'history:Ht("/luminal/")')
                    if relative.as_posix() == "index.html":
                        source = source.replace("<head>", '<head>\n    <base href="/luminal/">', 1)
                    data = source.encode("utf-8")
                target.write_bytes(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path, help="A new directory outside the repository")
    args = parser.parse_args()
    prepare(args.archive, args.output)
