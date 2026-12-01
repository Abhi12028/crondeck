#!/bin/sh
# crondeck-run: runs one cron job and records it for CronDeck.
# Installed by CronDeck to ~/.local/bin/crondeck-run. Do not edit; CronDeck rewrites it on start.
#
#   crondeck-run <slug> [--notify] [--keep DAYS] [--log FILE] -- '<command>'
#
# Saves output to $XDG_DATA_HOME/crondeck/runs/<slug>/<start-ms>.log and exit code + timing
# to <start-ms>.json. With --log, the command still writes to its own FILE; the lines it
# added during this run are copied into the run log.

slug=$1; shift
notify=0; keep=30; also=""
while [ $# -gt 0 ]; do
  case $1 in
    --notify) notify=1; shift ;;
    --keep) keep=$2; shift 2 ;;
    --log) also=$2; shift 2 ;;
    --) shift; break ;;
    *) break ;;
  esac
done

dir="${XDG_DATA_HOME:-$HOME/.local/share}/crondeck/runs/$slug"
mkdir -p "$dir" || exec /bin/sh -c "$1"   # can't record: still run the job
start=$(date +%s%3N)
log="$dir/$start.log"
before=0
[ -n "$also" ] && before=$(stat -c %s "$also" 2>/dev/null || echo 0)

/bin/sh -c "$1" >"$log" 2>&1
code=$?

[ -n "$also" ] && tail -c +"$((before + 1))" "$also" >>"$log" 2>/dev/null
end=$(date +%s%3N)
printf '{"start":%s,"end":%s,"code":%s}\n' "$start" "$end" "$code" >"$dir/$start.json"
find "$dir" -type f -mtime +"$keep" -delete 2>/dev/null

if [ "$notify" = 1 ] && [ "$code" -ne 0 ] && command -v notify-send >/dev/null 2>&1; then
  line=$(grep -iE 'error|fatal|exception|failed|traceback' "$log" | tail -n 1)
  DBUS_SESSION_BUS_ADDRESS=${DBUS_SESSION_BUS_ADDRESS:-unix:path=/run/user/$(id -u)/bus} \
    notify-send -a CronDeck -i dialog-error "$slug failed (exit $code)" "${line:-See CronDeck for the output.}" 2>/dev/null
fi
exit $code
