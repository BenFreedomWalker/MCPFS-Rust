#!/usr/bin/env bash


# tested with gemma-4-e2b-it-rust.Q3_K_M.gguf


cd -- "$(dirname -- "$(readlink -f -- "$0")")" || exit 1

./llama-server.exe \
    --model "model.gguf" \
    --host 127.0.0.1 \
    --port 8080 \
    --ctx-size 8192 \
    --threads 4 \
    --threads-batch 4 \
    --batch-size 256 \
    --ubatch-size 128 \
    --parallel 1 \
    --jinja \
    --perf \
    --mcp-servers-config "$(pwd)/mcp.json"

status=$?

echo
echo "llama.cpp exited with status: $status"
read -r -p "Press Enter to close..."

exit "$status"
