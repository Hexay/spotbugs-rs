# Sourced by the parity scripts: runs a command while no other parity script runs a JVM, because
# two of them do not fit into the memory of a small machine. Needs $oracle_dir.
# MANY_JVMS=1 turns that off.
one_jvm() {
  local lock="$oracle_dir/cache/jvm.lock" status
  if [ -n "${MANY_JVMS:-}" ]; then "$@"; return; fi
  until mkdir "$lock" 2>/dev/null; do
    # A lock this old was left behind by a script that was killed.
    if [ -n "$(find "$lock" -maxdepth 0 -mmin +10 2>/dev/null)" ]; then rmdir "$lock" 2>/dev/null; fi
    sleep 1
  done
  "$@"
  status=$?
  rmdir "$lock" 2>/dev/null
  return $status
}
