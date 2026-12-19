"""Recover the signed app bundle from our macOS standalone executable."""
import io
import pathlib
import re
import shutil
import sys
import tarfile
import zlib

data = pathlib.Path(sys.argv[1]).read_bytes()
dest = pathlib.Path(sys.argv[2])
for match in re.finditer(rb"\x1f\x8b\x08", data):
    try:
        stream = zlib.decompressobj(31)
        expanded = stream.decompress(memoryview(data)[match.start():], 240_000_000)
        if not stream.eof:
            continue
        with tarfile.open(fileobj=io.BytesIO(expanded), mode="r:") as archive:
            members = archive.getmembers()
            if "OxiGram.app/Contents/MacOS/OxiGram" not in archive.getnames():
                continue
            for member in members:
                parts = pathlib.PurePosixPath(member.name).parts
                if (
                    not parts or parts[0] != "OxiGram.app" or ".." in parts
                    or not (member.isfile() or member.isdir())
                ):
                    raise SystemExit("Unexpected app bundle entry")
            for member in members:
                target = dest / member.name
                if member.isdir():
                    target.mkdir(parents=True, exist_ok=True)
                else:
                    target.parent.mkdir(parents=True, exist_ok=True)
                    with archive.extractfile(member) as source, target.open("xb") as output:
                        shutil.copyfileobj(source, output)
                    target.chmod(member.mode & 0o777)
            break
    except (zlib.error, tarfile.TarError):
        continue
else:
    raise SystemExit("Cannot find embedded OxiGram.app")
