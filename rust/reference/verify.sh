#!/bin/sh
#
# Verifies the Rust differential fixtures against the unmodified NGINX C code.
#
# For every rust/reference/*.c verifier:
#   REF-FIXTURE:  fixture file name in rust/crates/nginx-core/tests/fixtures/
#   REF-SOURCES:  NGINX C files (relative to the repository root) to link in
#   REF-EXTRACT:  "<file> <function>" (repeatable): copies the function
#                 definition verbatim from <file> into extract/<function>.c,
#                 for verifiers that need a second build of one function
#                 (e.g. under another NGX_HAVE_* setting)
#   REF-LDFLAGS:  extra link flags, e.g. -Wl,--wrap=close to observe the
#                 system calls made by the NGINX code under test
#
# NGINX is configured in a temporary copy of the tree so the checkout stays
# clean. Sources are compiled straight from src/; nothing in src/ is changed.
#
# Usage: rust/reference/verify.sh [verifier-name ...]
#        rust/reference/verify.sh --generate verifier-name
#
# --generate runs "<verifier> --generate" and writes its standard output to
# the verifier's fixture (only verifiers that carry a generator support it),
# then verifies the new fixture.
# Environment: CC (default cc), REF_CFLAGS (extra flags, e.g. sanitizers),
#              REF_KEEP=1 keeps the temporary directory.
#
# Without arguments every verifier runs, and every fixture must be covered
# by exactly one verifier.

set -eu

GENERATE=0

if [ "${1:-}" = "--generate" ]; then
    if [ $# -ne 2 ]; then
        echo "usage: $0 --generate verifier-name" >&2
        exit 2
    fi
    GENERATE=1
    shift
fi

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
REF="$ROOT/rust/reference"
FIX="$ROOT/rust/crates/nginx-core/tests/fixtures"
CC=${CC:-cc}

WORK=$(mktemp -d "${TMPDIR:-/tmp}/ngx-ref.XXXXXX")

cleanup() {
    if [ "${REF_KEEP:-0}" = 1 ]; then
        echo "kept $WORK"
    else
        rm -rf "$WORK"
    fi
}
trap cleanup EXIT

# The C reference must be the original NGINX code of this checkout.
if git -C "$ROOT" rev-parse --git-dir >/dev/null 2>&1; then
    if ! git -C "$ROOT" diff --quiet HEAD -- src auto; then
        echo "error: src/ or auto/ has local modifications" >&2
        exit 1
    fi
    echo "NGINX C sources: tree $(git -C "$ROOT" rev-parse HEAD:src)"
fi

mkdir "$WORK/tree"
cp -R "$ROOT/auto" "$ROOT/src" "$WORK/tree/"
cp "$ROOT/auto/configure" "$WORK/tree/configure"

(cd "$WORK/tree" && ./configure --builddir="$WORK/objs" \
    --without-http --without-pcre >"$WORK/configure.log" 2>&1) || {
    cat "$WORK/configure.log" >&2
    exit 1
}

CFLAGS="-O1 -g -pipe -W -Wall -Werror -Wno-unused-parameter \
    -Wno-unused-function -ffunction-sections -fdata-sections ${REF_CFLAGS:-}"
INCS="-I$ROOT/src/core -I$ROOT/src/event -I$ROOT/src/event/modules \
    -I$ROOT/src/os/unix -I$WORK/objs -I$WORK/extract -I$REF"

mkdir "$WORK/extract"

# Prints one top-level function definition: return type line through "}".
extract() {
    awk -v fn="$2" '
        found == 0 && $0 ~ "^" fn "\\(" { found = 1; print prev }
        found == 1 { print; if ($0 == "}") exit }
        { prev = $0 }
    ' "$ROOT/$1"
}

if [ $# -gt 0 ]; then
    LIST=""
    for name in "$@"; do
        LIST="$LIST $REF/${name%.c}.c"
    done
else
    LIST=$(ls "$REF"/*.c)

    covered=$(sed -n 's/^ \* REF-FIXTURE: *//p' $LIST | sort)
    present=$(cd "$FIX" && ls *.tsv | sort)

    if [ "$covered" != "$present" ]; then
        echo "error: fixtures and verifiers differ:" >&2
        echo "$covered" >"$WORK/covered"
        echo "$present" >"$WORK/present"
        diff "$WORK/covered" "$WORK/present" >&2 || true
        exit 1
    fi
fi

status=0

for src in $LIST; do
    name=$(basename "$src" .c)
    fixture=$(sed -n 's/^ \* REF-FIXTURE: *//p' "$src")
    sources=$(sed -n 's/^ \* REF-SOURCES: *//p' "$src")
    ldflags=$(sed -n 's/^ \* REF-LDFLAGS: *//p' "$src")

    if [ -z "$fixture" ]; then
        echo "$name: missing REF-FIXTURE header" >&2
        status=1
        continue
    fi

    sed -n 's/^ \* REF-EXTRACT: *//p' "$src" | while read -r file fn; do
        extract "$file" "$fn" >"$WORK/extract/$fn.c"
        if ! grep -q '^}$' "$WORK/extract/$fn.c"; then
            echo "$name: cannot extract $fn from $file" >&2
            exit 1
        fi
    done

    objs=""
    for s in $sources; do
        o="$WORK/$name.$(echo "$s" | tr / _).o"
        # shellcheck disable=SC2086
        $CC $CFLAGS $INCS -c "$ROOT/$s" -o "$o"
        objs="$objs $o"
    done

    # shellcheck disable=SC2086
    $CC $CFLAGS $INCS "$src" $objs -Wl,--gc-sections $ldflags \
        -o "$WORK/$name"

    if [ "$GENERATE" = 1 ]; then
        "$WORK/$name" --generate >"$WORK/$fixture"
        mv "$WORK/$fixture" "$FIX/$fixture"
        echo "generated $fixture ($(wc -l <"$FIX/$fixture") lines)"
    fi

    "$WORK/$name" "$FIX/$fixture" || status=1
done

exit $status
