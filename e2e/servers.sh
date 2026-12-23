#!/bin/sh
# Throwaway mail (GreenMail) and calendar (Radicale) servers on this computer only.
#   e2e/servers.sh start|stop
set -eu
cd "$(dirname "$0")"
stop() { podman rm -f simple-mail-e2e-mail simple-mail-e2e-dav > /dev/null 2>&1 || true; }
[ "${1:-start}" != stop ] || { stop; exit 0; }
stop
podman run -d --name simple-mail-e2e-mail -p 127.0.0.1:3025:3025 -p 127.0.0.1:3143:3143 -p 127.0.0.1:3465:3465 -p 127.0.0.1:3993:3993 \
  -e GREENMAIL_OPTS='-Dgreenmail.setup.test.all -Dgreenmail.hostname=0.0.0.0 -Dgreenmail.users=me:secret@example.test -Dgreenmail.users.login=email' \
  docker.io/greenmail/standalone:2.1.8 > /dev/null
podman run -d --name simple-mail-e2e-dav -p 127.0.0.1:5232:5232 -v "$PWD/radicale.conf:/config/config:ro,Z" docker.io/tomsquest/docker-radicale:latest > /dev/null
for port in 3025 3143 5232; do
  for _ in $(seq 60); do
    python3 -c "import socket,sys; s=socket.create_connection(('127.0.0.1', $port), 1); s.settimeout(1); s.send(b'\r\n'); sys.exit(0 if s.recv(1) else 1)" 2>/dev/null && break
    sleep 1
  done
done
