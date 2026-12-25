#!/usr/bin/env bash
# scripts/linux/cross.sh <x86_64|aarch64> <cargo command and arguments...>: builds and links this tree for Linux from Windows (Git Bash),
# without Docker or WSL: Rust's own compiler, and zig as the C compiler and linker. The programs are in $N4N0_LINUX_CROSS/target/<triple>/release.
#
#   scripts/linux/cross.sh setup
#   scripts/linux/cross.sh aarch64 build --locked -p orbiters-desktop
#
# Rust's standard library for the triples is check.sh's ($N4N0_LINUX_T0, `check.sh setup` first). Everything else is in one folder,
# $N4N0_LINUX_CROSS (default H:/n4n0-linux-arm64): zig 0.16.0 from ziglang.org (0.4 GB) and the target; delete the folder to undo.
# To try a change, not to ship: the release profile without link-time optimization, orbiters-desktop itself barely optimized
# (N4N0_FULL=1: as the release has it).
set -u
main() {
T0=${N4N0_LINUX_T0:-H:/n4n0-linux-t0} C=${N4N0_LINUX_CROSS:-H:/n4n0-linux-arm64}
here=$(cd "$(dirname "$0")/../.." && pwd -W)
if [[ ${1:-} == setup ]]; then
  mkdir -p "$C/bin" "$C/x" || exit 1
  if [[ ! -x $C/zig/zig.exe ]]; then
    name=zig-x86_64-windows-0.16.0
    curl -fsSL "https://ziglang.org/download/0.16.0/$name.zip" -o "$C/x/zig.zip" || exit 1
    [[ $(sha256sum < "$C/x/zig.zip" | cut -d' ' -f1) == 68659eb5f1e4eb1437a722f1dd889c5a322c9954607f5edcf337bc3684a75a7e ]] || { echo "zig: not what ziglang.org names" >&2; exit 1; }
    (cd "$C/x" && unzip -q zig.zip && mv "$name" ../zig) || exit 1
  fi
  rm -rf "$C/x"
  rustc -O -C strip=symbols -o "$C/bin/cc.exe" "$here/scripts/linux/cross.rs" && cp "$C/bin/cc.exe" "$C/bin/cxx.exe" && cp "$C/bin/cc.exe" "$C/bin/ar.exe" || exit 1
  echo "ready in $C"
  exit 0
fi
case ${1:-} in x86_64|aarch64) triple=$1-unknown-linux-gnu ;; *) sed -n '2,13p' "$0" >&2; exit 2 ;; esac
# (glibc 2.31: Debian 11 and Ubuntu 20.04, and everything after.)
export N4N0_ZIG=$C/zig/zig.exe N4N0_ZIG_TARGET=$1-linux-gnu.2.31 ZIG_GLOBAL_CACHE_DIR=$C/zig-cache ZIG_LOCAL_CACHE_DIR=$C/zig-cache
shift
[[ -x $C/bin/cc.exe && -x $N4N0_ZIG && -d $T0/sysroot ]] || { echo "run check.sh setup and cross.sh setup first" >&2; exit 2; }
[[ -n ${DESK_STOP:-} && -e $DESK_STOP ]] && exit 75
free=$(df -BG --output=avail "$C" | tail -1 | tr -dc 0-9)
(( free >= ${N4N0_LEAST_GB:-9} )) || { echo "only $free GB free for $C" >&2; exit 3; }
under=${triple//-/_} upper=$(echo "${triple//-/_}" | tr a-z A-Z)
export CARGO_TARGET_DIR=$C/target CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_DEBUG=0
export CC_$under="$C/bin/cc.exe" CXX_$under="$C/bin/cxx.exe" AR_$under="$C/bin/ar.exe"
export CARGO_TARGET_${upper}_RUSTFLAGS="--sysroot $T0/sysroot" CARGO_TARGET_${upper}_LINKER="$C/bin/cc.exe" PKG_CONFIG_ALLOW_CROSS=1
light=(--config 'profile.release.package.orbiters-desktop.opt-level=1')
[[ -n ${N4N0_FULL:-} ]] && light=()
cd "$here" && command=$1 && shift && exec cargo "$command" --release --target "$triple" "${light[@]}" "$@"
}
main "$@"; exit
