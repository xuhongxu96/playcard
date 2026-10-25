#!/usr/bin/env bash
# Wrapper around `pnpm tauri ios ...`.
#
# `bonjour-sys` generates DNS-SD bindings with bindgen while cross-compiling to
# iOS. Bindgen runs on the host, so point it at the host macOS SDK headers;
# without this it cannot find dns_sd.h / dispatch/dispatch.h.
set -euo pipefail

SDK="$(xcrun --sdk macosx --show-sdk-path)"
export BINDGEN_EXTRA_CLANG_ARGS="-isysroot ${SDK} -I${SDK}/usr/include${BINDGEN_EXTRA_CLANG_ARGS:+ ${BINDGEN_EXTRA_CLANG_ARGS}}"

# bindgen's clang-sys also needs libclang. Prefer the one shipped with Xcode so
# this works on CI runners without Homebrew LLVM.
XCODE_LIB="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
if [ -f "${XCODE_LIB}/libclang.dylib" ]; then
  export LIBCLANG_PATH="${XCODE_LIB}${LIBCLANG_PATH:+:${LIBCLANG_PATH}}"
fi

exec pnpm tauri ios "$@"
