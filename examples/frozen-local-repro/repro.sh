#!/usr/bin/env bash
# What happens to a sender's call when its internal message reaches an account
# whose storage rent is unpaid, until the account freezes?
#
# The probe (src/lib.rs) is sender and target at once. The sender P is deployed
# externally and creates targets in its own DApp with 10,000,000 SHELL each.
# The clock then jumps far enough for each target's rent to exceed its balance.
# Every probe.touch proposes a FUEL reserve of 1000 SHELL and asks a callback.
#   local, no value:  P (same DApp, local-free route) touches T1 with no value;
#   local, 3 SHELL:   P touches T2 with 3 SHELL (the 3,000,000 FUEL fee);
#   cross-DApp:       Q, in a DApp of its own (paid route), touches T3 with no
#                     value.
# Each scenario pokes its target four times and prints, per poke, the sender's
# call result, the callback status and the target's unpaid count.
#
# Requires avm-contract-build, avm-local-stand and jq, from one distribution.
# Exit status: 0 when every poke commits the sender's call (the touch fails
# alone), 1 when a poke rejects the sender's whole call, 2 on any other result.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
sdk_home="${AVM_SDK_HOME:-${HOME}/.local/share/avm-sdk}"
build="${AVM_CONTRACT_BUILD:-avm-contract-build}"
stand="${AVM_LOCAL_STAND:-avm-local-stand}"
profile="${AVM_WASMTIME_PROFILE:-${sdk_home}/current/profiles/wasmtime-release-profile.v1}"
work="${AVM_FROZEN_LOCAL_WORK:-}"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --builder|--stand|--profile|--out)
      [[ $# -ge 2 && -n $2 ]] || { echo "missing value for $1" >&2; exit 2; }
      case "$1" in
        --builder) build="$2" ;; --stand) stand="$2" ;;
        --profile) profile="$2" ;; --out) work="$2" ;;
      esac
      shift 2 ;;
    --help)
      echo "usage: repro.sh [--builder COMMAND] [--stand COMMAND] [--profile FILE] [--out DIRECTORY]"
      exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
if [[ -z $work ]]; then work="$(mktemp -d)"; echo "output: $work"; fi
mkdir -p "$work"
[[ ! -e $work/probe.state ]] || { echo "choose a fresh --out directory" >&2; exit 2; }
state="$work/probe.state"
artifacts="$here/target/avm"
time=1800000000
step=0

fail() { echo "frozen-local repro failed: $*" >&2; exit 2; }
run() { "$stand" "$1" --state "$state" --wasmtime-profile "$profile" "${@:2}"; }
clock() { time=$((time + 10)); echo --block-time "$time" --created-at "$time" --expire-at "$((time + 3600))" --fuel-fee-shells "$1"; }
# A little-endian u32 at byte offset $2 of the hex string $1.
u32_at() { local h="${1:$(($2 * 2)):8}"; echo $((16#${h:6:2}${h:4:2}${h:2:2}${h:0:2})); }
# The low 8 bytes of a little-endian u128 at byte offset $2.
u64_at() { local h="${1:$(($2 * 2)):16}" r="" i; for ((i = 14; i >= 0; i -= 2)); do r+="${h:i:2}"; done; echo $((16#$r)); }
le128() { local v=$1 out="" i; for ((i = 0; i < 16; i++)); do out+="$(printf %02x $((v & 255)))"; v=$((v >> 8)); done; echo "$out"; }

"$build" build --manifest-path "$here/Cargo.toml" >"$work/build.log"
run init >"$work/init.json"
owner="$(jq -r .identities.developer "$work/init.json")"
files=(--wasm "$artifacts/contract.wasm" --acab "$artifacts/contract.acab" --descriptor "$artifacts/contract.descriptor")

# An external deploy: the first contract of its own DApp. The first one
# publishes the code; the next ones name the published package.
external() {
  local args=("${@:2}" --salt-hex "$1" --init-json '"0x00"' --owner-id "$owner") address
  address="$(run deploy "${args[@]}" --quote-address $(clock 10000) | jq -r .address)"
  run fund-user --address "$address" --shells 1000000000000 >/dev/null
  run deploy "${args[@]}" $(clock 10000) >"$work/deploy-$1.json" 2>&1 || true
  [[ "$(jq -r .status "$work/deploy-$1.json")" == ok ]] || fail "deploy of $1: $(head -c 400 "$work/deploy-$1.json")"
  echo "$address"
}
call() {
  step=$((step + 1))
  run call --address "$1" --method "$2" --args-json "\"0x$3\"" --identity developer --extra-currencies '' \
    $(clock 100000) >"$work/$(printf %02d $step)-$2.json" 2>"$work/$(printf %02d $step)-$2.err" || true
  cat "$work/$(printf %02d $step)-$2.json"
}
raw() { run inspect --account "$1" | jq -r .raw_state; }
unpaid() { run inspect | jq -r --arg a "$1" '.accounts[] | select(.address == $a) | "\(.storage_unpaid_tx_count) due=\(.storage_due_payment)"'; }

P="$(external 00 "${files[@]}")"
dapp="${P%%:*}"
run inspect >"$work/registry.json"
selection="$(jq -r '.prepared_selection_ids[0]' "$work/registry.json")"
package="$(jq -r --arg k "02$selection" '.registry_entries[] | select(.key == $k) | .value[64:128]' "$work/registry.json")"
[[ $package =~ ^[0-9a-f]{64}$ ]] || fail "package id not found"
Q="$(external 01 --package-id "$package" --selected-code-id "$selection")"
[[ "${Q%%:*}" != "$dapp" ]] || fail "Q shares P's DApp"
target() {
  local id
  id="$(run deploy --package-id "$package" --selected-code-id "$selection" --salt-hex "$1" --init-json '"0x00"' \
    --owner-id "$owner" --quote-address $(clock 10000) | jq -r '.address | split(":")[1]')"
  [[ "$(call "$P" probe.spawn "$1" | jq -r .status)" == ok ]] || fail "spawn $1"
  echo "$dapp:$id"
}
T1="$(target 01)"
T2="$(target 02)"
T3="$(target 03)"
T4="$(target 04)"
for t in "$T1" "$T2" "$T3" "$T4"; do
  [[ "$(raw "$t")" == 46525a31* ]] || fail "target $t not created"
done
echo "targets: $T1 $T2 $T3 $T4 (unpaid: $(unpaid "$T1"))"

# Far enough for the rent of a target to exceed its 10,000,000 SHELL.
time=$((time + 1000000))

rejected=0
scenario() {
  local label=$1 sender=$2 to=$3 value=$4 n out r
  echo "== $label"
  for n in 1 2 3 4; do
    out="$(call "$sender" probe.poke "${to%%:*}${to##*:}$(le128 "$value")")"
    grep -q '"error"' <<<"$out" && grep -q 'InvalidFuelFee\|charge failed' <<<"$out" && rejected=1
    r="$(raw "$sender")"
    echo "   poke $n: call=$(jq -c '{status, error, status_code}' <<<"$out")"
    echo "           sender: pokes=$((16#${r:370:2})) callbacks=$((16#${r:368:2})) last_status=$(u32_at "$r" 164) shell_back=$(u64_at "$r" 168); target unpaid=$(unpaid "$to")"
  done
}
scenario "local, no value (P -> T1)" "$P" "$T1" 0
scenario "local, 3 SHELL (P -> T2)" "$P" "$T2" 3
scenario "local, 1,000,000 SHELL (P -> T4)" "$P" "$T4" 1000000
scenario "cross-DApp, no value (Q -> T3)" "$Q" "$T3" 0

if ((rejected)); then
  echo "RESULT: a poke rejected the sender's whole call"; exit 1
fi
echo "RESULT: every poke committed the sender's call"; exit 0
