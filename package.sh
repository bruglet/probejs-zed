#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
dest="${1:-$HOME/.var/app/dev.zed.Zed/data/zed/extensions/installed/probejs}"
export PROBEJS_BUNDLED="$dest/probejs-zed"
cargo build --release --locked
cargo build --release --locked --target wasm32-wasip2 --manifest-path extension/Cargo.toml
mkdir -p dist/probejs
install -m 755 target/release/probejs-zed dist/probejs/
install -m 644 extension/target/wasm32-wasip2/release/probejs.wasm dist/probejs/extension.wasm
install -m 644 extension/extension.toml dist/probejs/
if [[ -d .build/node_modules/@typescript/native-preview-linux-x64 ]]; then
  mkdir -p dist/probejs/typescript
  cp -R .build/node_modules/@typescript/native-preview-linux-x64/{lib,LICENSE,NOTICE.txt} dist/probejs/typescript/
fi
echo "Built dist/probejs for $dest"
