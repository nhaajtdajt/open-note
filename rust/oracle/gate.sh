#!/usr/bin/env bash
# Checks the port of Core with rust-anything: records what the C# app's Core answers (its own random
# inputs and ours), compares the port, tries new inputs, then runs its gate.
# Usage: RA=/d/ref-rust-anything/target/release/rust-anything.exe ./gate.sh [seed of the new inputs]
set -euo pipefail
cd "$(dirname "$0")"
export PATH=/c/msys64/ucrt64/bin:$PATH RUSTUP_TOOLCHAIN=1.97.0-x86_64-pc-windows-gnu
RA=${RA:-/d/ref-rust-anything/target/release/rust-anything.exe}
seed=${1:-7}

mkdir -p unit/facade/Core
cp ../../src/OpenNote/Core/*.cs unit/facade/Core/ # it only reads the project around the facade, and nothing git ignores
trap 'rm -rf unit/facade/Core' EXIT
dotnet build --nologo -v q -clp:ErrorsOnly
mkdir -p gate/.rust-anything
dotnet run --no-build -- inputs 7 12 > gate/.rust-anything/inputs.jsonl

"$RA" build gate
"$RA" record gate --count 60 --inputs gate/.rust-anything/inputs.jsonl
"$RA" diff gate
"$RA" fuzz gate --cases 12 --seed "$seed" --generator "$(cygpath -m "$PWD")/bin/Debug/net10.0-windows/oracle.exe inputs" ||
  echo "fuzz did not pass"
"$RA" gate gate
