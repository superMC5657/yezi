"""Count the exact offline seed in each uncompressed release executable."""

from pathlib import Path
import sys


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit("Usage: check_catalog.py EXECUTABLE [EXECUTABLE ...]")
    seed = (Path(__file__).resolve().parents[2] / "assets/data/catalog.json").read_bytes()
    if not seed:
        sys.exit("Empty offline catalog")
    for path in map(Path, sys.argv[1:]):
        binary = path.read_bytes()
        copies = binary.count(seed)
        print(f"{path}: {len(binary):,} bytes, catalog.json x {copies}")
        if copies != 1:
            sys.exit(f"Expected one copy of the offline catalog in {path}, found {copies}")
