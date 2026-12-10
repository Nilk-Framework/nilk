#!/usr/bin/env bash
# Local chains for the Web3 integration tests (#78): anvil (EVM),
# solana-test-validator and the Stellar quickstart container.
#
#   scripts/web3-local-chains.sh up     # start them and wait until ready
#   scripts/web3-local-chains.sh test   # up, run the tests, down
#   scripts/web3-local-chains.sh down   # stop them
#
# Needs anvil (Foundry), solana-test-validator (Agave) and Docker. The
# tests read the endpoints from NILK_EVM_RPC, NILK_SOLANA_RPC and
# NILK_HORIZON_URL; without them they're skipped (they're #[ignore]d).
set -euo pipefail

STATE="${TMPDIR:-/tmp}/nilk-web3-chains"
EVM_RPC="http://127.0.0.1:8545"
SOLANA_RPC="http://127.0.0.1:8899"
# 8000 is solana-test-validator's gossip port.
HORIZON_URL="http://127.0.0.1:8001"
STELLAR_CONTAINER="nilk-stellar"

wait_for() {
  local name="$1" check="$2" tries="${3:-120}"
  for _ in $(seq "$tries"); do
    if eval "$check" >/dev/null 2>&1; then
      echo "$name is ready"
      return 0
    fi
    sleep 1
  done
  echo "$name didn't start in ${tries}s" >&2
  return 1
}

rpc_ok() {
  curl -sf -X POST -H 'content-type: application/json' --data "$2" "$1" | grep -q '"result"'
}

up() {
  mkdir -p "$STATE"
  if ! rpc_ok "$EVM_RPC" '{"jsonrpc":"2.0","id":1,"method":"eth_chainId","params":[]}'; then
    anvil --port 8545 --silent >"$STATE/anvil.log" 2>&1 &
    echo $! >"$STATE/anvil.pid"
  fi
  if ! rpc_ok "$SOLANA_RPC" '{"jsonrpc":"2.0","id":1,"method":"getHealth"}'; then
    solana-test-validator --reset --quiet --ledger "$STATE/solana-ledger" \
      >"$STATE/solana.log" 2>&1 &
    echo $! >"$STATE/solana.pid"
  fi
  if ! docker inspect "$STELLAR_CONTAINER" >/dev/null 2>&1; then
    docker run -d --rm --name "$STELLAR_CONTAINER" -p 8001:8000 \
      stellar/quickstart:latest --local >/dev/null
  fi

  wait_for anvil "rpc_ok $EVM_RPC '{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"eth_chainId\",\"params\":[]}'" 60
  wait_for solana-test-validator "rpc_ok $SOLANA_RPC '{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getHealth\"}'" 120
  # Horizon answers before it has ingested a ledger; friendbot needs one.
  wait_for horizon "curl -sf $HORIZON_URL/ | grep -Eq '\"history_latest_ledger\": *[1-9]'" 300
  # Without an addr, a running friendbot answers 400.
  wait_for friendbot "curl -s -o /dev/null -w '%{http_code}' '$HORIZON_URL/friendbot' | grep -q '^400'" 300

  cat <<ENV
export NILK_EVM_RPC=$EVM_RPC
export NILK_SOLANA_RPC=$SOLANA_RPC
export NILK_HORIZON_URL=$HORIZON_URL
ENV
}

down() {
  for name in anvil solana; do
    if [[ -f "$STATE/$name.pid" ]]; then
      kill "$(cat "$STATE/$name.pid")" 2>/dev/null || true
      rm -f "$STATE/$name.pid"
    fi
  done
  docker stop "$STELLAR_CONTAINER" >/dev/null 2>&1 || true
  rm -rf "$STATE/solana-ledger"
}

run_tests() {
  export NILK_EVM_RPC="$EVM_RPC" NILK_SOLANA_RPC="$SOLANA_RPC" NILK_HORIZON_URL="$HORIZON_URL"
  cargo test -p nilk-evm -p nilk-solana -p nilk-stellar --test local_chain -- --ignored --test-threads 1
}

case "${1:-}" in
  up) up ;;
  down) down ;;
  test)
    trap down EXIT
    up >/dev/null
    run_tests
    ;;
  *)
    echo "usage: $0 up|down|test" >&2
    exit 2
    ;;
esac
