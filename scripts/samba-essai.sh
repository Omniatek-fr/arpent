#!/usr/bin/env bash
# Throwaway Samba server for the tests: no root needed, loopback only.
# Usage: samba-essai.sh start <dir> [port]   |   samba-essai.sh stop <dir>
# Shares: "prive" (user essai / password essai-mdp), "invite" (guest, read-write),
#         "lecture" (guest, read-only), "cache$" (hidden).
set -euo pipefail
action=${1:?start|stop}; dir=${2:?directory}; port=${3:-4445}
conf="$dir/smb.conf"
case "$action" in
  start)
    mkdir -p "$dir"/{etat,prive,invite,lecture,cache}
    user=$(id -un)
    cat > "$conf" <<CONF
[global]
  workgroup = ESSAI
  netbios name = ARPENTESSAI
  server role = standalone server
  interfaces = 127.0.0.1
  bind interfaces only = yes
  smb ports = $port
  disable netbios = yes
  map to guest = Bad User
  guest account = $user
  username map = $dir/users.map
  passdb backend = tdbsam:$dir/etat/passdb.tdb
  private dir = $dir/etat
  lock directory = $dir/etat
  state directory = $dir/etat
  cache directory = $dir/etat
  pid directory = $dir/etat
  ncalrpc dir = $dir/etat/ncalrpc
  log file = $dir/etat/log
  max log size = 1000
  log level = 1
  load printers = no
  printcap name = /dev/null
  server min protocol = SMB2
  rpc start on demand helpers = yes
[prive]
  path = $dir/prive
  read only = no
  valid users = $user
[invite]
  path = $dir/invite
  read only = no
  guest ok = yes
[lecture]
  path = $dir/lecture
  read only = yes
  guest ok = yes
[cache\$]
  path = $dir/cache
  guest ok = yes
CONF
    echo "$user = essai" > "$dir/users.map"
    printf 'essai-mdp\nessai-mdp\n' | pdbedit -s "$conf" -a -t -u "$user" >/dev/null
    smbd -s "$conf" -D
    for _ in $(seq 50); do (echo > "/dev/tcp/127.0.0.1/$port") 2>/dev/null && exit 0; sleep 0.1; done
    echo "smbd did not start, see $dir/etat/log" >&2; exit 1 ;;
  stop)
    [ -f "$dir/etat/smbd.pid" ] && kill "$(cat "$dir/etat/smbd.pid")" || true ;;
esac
