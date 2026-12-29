# Sourced by parity.sh: hides what differs between two runs of the Java original, and nothing else.
# Needs $started_ms, $written and $native_root.

# SpotBugs reports the current time when no class has a plausible date; only then is it volatile.
mask_fallback_time() {
  local time
  time="$(grep -a -m1 -oE '<BugCollection .* timestamp="[0-9]+"' "$1" | grep -oE '[0-9]+"$' | tr -d '"')"
  if [ -n "$time" ] && [ "$time" -ge "$started_ms" ]; then
    sed -b -E '/<(BugCollection|FindBugsSummary) /s/ timestamp="[^"]*"/ timestamp="now"/' "$1"
  else
    cat "$1"
  fi
}

# The directories belong to one copy of the port, but all copies share the cache.
mask() {
  local backslash='[\]{1,2}' # two in JSON
  # Without -b, sed on Windows drops the carriage returns that println writes there.
  mask_fallback_time "$1" | sed -b -E \
    -e '/<ClassProfile /d' \
    -e '/<BugCollection /s/ analysisTimestamp="[^"]*"/ analysisTimestamp="*"/' \
    -e '/<FindBugsSummary /s/ (cpu_seconds|clock_seconds|peak_mbytes|alloc_mbytes|gc_seconds)="[^"]*"/ \1="*"/g' \
    -e 's/^[A-Z][a-z]{2} [0-9]{1,2}, [0-9]{4},? [0-9]{1,2}:[0-9]{2}:[0-9]{2}.[AP]M (edu\.umd)/LOGTIME \1/' \
    -e 's/([\/]spotbugs)[0-9]+\.zip/\1*.zip/g' \
    -e "s|$written|@OUT@|g" \
    -e "s|${written//\//$backslash}|@OUT@|g" \
    -e "s|$native_root|@ROOT@|g" \
    -e "s|${native_root//\//$backslash}|@ROOT@|g"
}
