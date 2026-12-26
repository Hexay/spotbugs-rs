# Sourced by the scripts that need Python: on Windows it is only reliable as `py`.
python3_() {
  if command -v py >/dev/null; then py -3 "$@"; else python3 "$@"; fi
}
