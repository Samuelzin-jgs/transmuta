#!/bin/bash
# Makes target/transmuta-<version>-linux-x86_64.tar.zst from this computer's runtime: program, plugins, credits, installer.
set -euo pipefail
cd "$(dirname "$0")"
python3 -I creditos.py > CREDITOS.md
cargo build --release
name=transmuta-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)-linux-x86_64
stage=target/pacote/$name
rm -rf target/pacote
mkdir -p "$stage"
cp -a target/release/transmuta instalar.sh README.md CREDITOS.md assets "$stage/"
# Hard links: no second copy of 1.3 GB. The config has this computer's paths and is written again at each start.
cp -al ~/.local/share/transmuta/runtime "$stage/runtime"
rm -rf "$stage"/runtime/{config,include} "$stage"/runtime/lib/python3*/site-packages/lib64
tar -C target/pacote -cf - "$name" | zstd -q -f -T8 -12 -o "target/$name.tar.zst"
rm -rf target/pacote
ls -lh "target/$name.tar.zst"
