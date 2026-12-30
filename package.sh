#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
dest="$(realpath -m "${NANOFAB_DEST:-../.output/nanofab-studio}")"
mkdir -p "$dest"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
examples=(
  Closed-Neck.json Seed-Continue.json Wet-Split.json Rounded-Growth.json
  Auto-Canvas.json CMP-Stop.json Contact-CD.json Cu-Array.json Cu-Fill.json
  DRAM-1T1C.json DRAM-Cylinder.json DRAM-Pillar.json Hex-Array.json
  Integration-Edit.json Linked-Array.json Local-Recess.json NAND-Stairs.json
  Physics-DRAM.json Physics-Etch.json Physics-NAND.json Release.json
  Ru-Contact.json Ru-Stop.json
)
cp README.md Process-review.md assets/Noto-LICENSE "${examples[@]/#/examples/}" "$stage/"
cp "${examples[@]/#/examples/}" "$dest/"
python3 - "$stage" <<'PY'
import json,pathlib,subprocess,sys
stage=pathlib.Path(sys.argv[1])
packages={}
for target in ['aarch64-unknown-linux-gnu','x86_64-pc-windows-gnu']:
    info=json.loads(subprocess.check_output(['cargo','metadata','--format-version=1','--locked','--filter-platform',target]))
    packages.update({p['id']:p for p in info['packages'] if p['source']})
with open(stage/'Third-party.txt','w') as f:
    for _,p in sorted(packages.items()):
        print(p['name'],p['version'],p['license'],p['repository'],file=f)
        root=pathlib.Path(p['manifest_path']).parent
        for path in sorted(root.glob('LICENSE*')):
            if path.is_file() and path.stat().st_size<100000:
                print(path.read_text(errors='replace'),file=f)
PY
cp target/x86_64-pc-windows-gnu/release/nanofab.exe "$stage/NanoFab.exe"
docs=(README.md Process-review.md Noto-LICENSE Third-party.txt)
# Build fresh archives. Updating an old ZIP can resurrect removed modules.
(cd "$stage" && zip -q NanoFab-Windows-x64.zip NanoFab.exe "${docs[@]}" "${examples[@]}")
cp target/release/nanofab "$stage/"
tar -czf "$stage/NanoFab-Linux-arm64.tar.gz" -C "$stage" nanofab "${docs[@]}" "${examples[@]}"
# The source archive includes legacy fixtures used by the test suite.
zip -q "$stage/NanoFab-Source.zip" Cargo.toml Cargo.lock README.md Process-review.md package.sh src/*.rs assets/* "${examples[@]/#/examples/}" examples/Inspection.json examples/Target-DOE.json
archives=(NanoFab-Windows-x64.zip NanoFab-Linux-arm64.tar.gz NanoFab-Source.zip)
cp "${archives[@]/#/$stage/}" "$dest/"
cp Process-review.md "$dest/"
cp README.md "$dest/Guide.txt"
(cd "$dest" && sha256sum "${archives[@]}" Process-review.md Guide.txt "${examples[@]}" > SHA256SUMS.txt)
