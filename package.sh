#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
dest="$(realpath -m "${NANOFAB_DEST:-../.output/nanofab-studio}")"
mkdir -p "$dest"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
cp README.md Process-review.md assets/Noto-LICENSE examples/Cu-Array.json examples/Inspection.json examples/Auto-Canvas.json examples/DRAM-1T1C.json examples/CMP-Stop.json examples/Ru-Stop.json examples/Cu-Fill.json examples/Release.json examples/Contact-CD.json examples/Local-Recess.json examples/DRAM-Cylinder.json examples/DRAM-Pillar.json examples/Physics-Etch.json examples/Physics-DRAM.json examples/Physics-NAND.json examples/NAND-Stairs.json examples/Hex-Array.json examples/Linked-Array.json examples/Integration-Edit.json examples/Target-DOE.json examples/Ru-Contact.json "$stage/"
cp examples/Cu-Array.json examples/Inspection.json examples/Auto-Canvas.json examples/DRAM-1T1C.json examples/CMP-Stop.json examples/Ru-Stop.json examples/Cu-Fill.json examples/Release.json examples/Contact-CD.json examples/Local-Recess.json examples/DRAM-Cylinder.json examples/DRAM-Pillar.json examples/Physics-Etch.json examples/Physics-DRAM.json examples/Physics-NAND.json examples/NAND-Stairs.json examples/Hex-Array.json examples/Linked-Array.json examples/Integration-Edit.json examples/Target-DOE.json examples/Ru-Contact.json "$dest/"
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
printf '@echo off\r\ncd /d "%%~dp0"\r\nstart /wait "" "NanoFab.exe" --bench\r\nif exist NanoFab-bench.txt start "" notepad.exe NanoFab-bench.txt\r\n' > "$stage/Benchmark.cmd"
(cd "$stage" && zip -q "$dest/NanoFab-Windows-x64.zip" NanoFab.exe Benchmark.cmd README.md Process-review.md Cu-Array.json Inspection.json Auto-Canvas.json DRAM-1T1C.json CMP-Stop.json Ru-Stop.json Cu-Fill.json Release.json Contact-CD.json Local-Recess.json DRAM-Cylinder.json DRAM-Pillar.json Physics-Etch.json Physics-DRAM.json Physics-NAND.json NAND-Stairs.json Hex-Array.json Linked-Array.json Integration-Edit.json Target-DOE.json Ru-Contact.json Noto-LICENSE Third-party.txt)
cp target/release/nanofab "$stage/"
tar -czf "$dest/NanoFab-Linux-arm64.tar.gz" -C "$stage" nanofab README.md Process-review.md Cu-Array.json Inspection.json Auto-Canvas.json DRAM-1T1C.json CMP-Stop.json Ru-Stop.json Cu-Fill.json Release.json Contact-CD.json Local-Recess.json DRAM-Cylinder.json DRAM-Pillar.json Physics-Etch.json Physics-DRAM.json Physics-NAND.json NAND-Stairs.json Hex-Array.json Linked-Array.json Integration-Edit.json Target-DOE.json Ru-Contact.json Noto-LICENSE Third-party.txt
zip -q "$dest/NanoFab-Source.zip" Cargo.toml Cargo.lock README.md Process-review.md package.sh src/*.rs assets/* examples/Cu-Array.json examples/Inspection.json examples/Auto-Canvas.json examples/DRAM-1T1C.json examples/CMP-Stop.json examples/Ru-Stop.json examples/Cu-Fill.json examples/Release.json examples/Contact-CD.json examples/Local-Recess.json examples/DRAM-Cylinder.json examples/DRAM-Pillar.json examples/Physics-Etch.json examples/Physics-DRAM.json examples/Physics-NAND.json examples/NAND-Stairs.json examples/Hex-Array.json examples/Linked-Array.json examples/Integration-Edit.json examples/Target-DOE.json examples/Ru-Contact.json
cp Process-review.md "$dest/"
cp README.md "$dest/Guide.txt"
cp NanoFab-bench.txt "$dest/ARM64-bench.txt"
(cd "$dest" && sha256sum NanoFab-* Process-review.md Cu-Array.json Inspection.json Auto-Canvas.json DRAM-1T1C.json CMP-Stop.json Ru-Stop.json Cu-Fill.json Release.json Contact-CD.json Local-Recess.json DRAM-Cylinder.json DRAM-Pillar.json Physics-Etch.json Physics-DRAM.json Physics-NAND.json NAND-Stairs.json Hex-Array.json Linked-Array.json Integration-Edit.json Target-DOE.json Ru-Contact.json > SHA256SUMS.txt)
