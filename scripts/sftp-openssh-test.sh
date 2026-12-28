#!/usr/bin/env bash
# Runs the SFTP client against a real OpenSSH server (Linux, macOS): one that this script starts on
# 127.0.0.1, as the user who runs it, with keys of its own in a folder that is deleted
# afterwards. Nothing of the computer's own SSH setup is read or changed. The tests that run
# everywhere use a server made of the same libraries as the client; this one says whether the
# server that nearly everybody has understands it too.
#
#   scripts/sftp-openssh-test.sh        needs sshd (Debian/Ubuntu: sudo apt-get install openssh-server;
#                                       macOS has it)
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"

sshd=$(command -v sshd || echo /usr/sbin/sshd)
[ -x "$sshd" ] || { echo "There is no sshd on this computer"; exit 1; }
# On Linux OpenSSH wants this folder, which otherwise the system's own SSH service makes.
[ "$(uname)" != Linux ] || [ -d /run/sshd ] || sudo -n mkdir -p /run/sshd

work=$(mktemp -d)
port=${SFTP_TEST_PORT:-22722}
trap 'kill "$(cat "$work/pid" 2>/dev/null)" 2>/dev/null || true; rm -rf "$work"' EXIT

ssh-keygen -q -t ed25519 -N '' -f "$work/host_key"
ssh-keygen -q -t ed25519 -N '' -f "$work/id_ed25519"
ssh-keygen -q -t rsa -b 3072 -N '' -f "$work/id_rsa"
ssh-keygen -q -t ecdsa -N 'open sesame' -f "$work/id_ecdsa"
cat "$work"/id_*.pub > "$work/authorized_keys"
chmod 600 "$work/authorized_keys"
mkdir "$work/files"
cat > "$work/sshd_config" <<CONFIG
Port $port
ListenAddress 127.0.0.1
HostKey $work/host_key
PidFile $work/pid
AuthorizedKeysFile $work/authorized_keys
PasswordAuthentication no
KbdInteractiveAuthentication no
UsePAM no
StrictModes no
Subsystem sftp internal-sftp
LogLevel VERBOSE
CONFIG
"$sshd" -f "$work/sshd_config" -E "$work/log"
for _ in $(seq 50); do
  (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break
  sleep 0.1
done

# Once with each kind of key; the last one has a passphrase.
for key in id_ed25519 id_rsa id_ecdsa; do
  echo "--- $key"
  CATAMARAN_SFTP_SERVER="127.0.0.1:$port" CATAMARAN_SFTP_USER="$(id -un)" CATAMARAN_SFTP_KEY="$work/$key" \
    CATAMARAN_SFTP_PASSPHRASE="$([ "$key" = id_ecdsa ] && echo 'open sesame' || true)" \
    CATAMARAN_SFTP_DIR="$work/files" CATAMARAN_SFTP_DIR_HERE="$work/files" \
    cargo test -p catamaran-core --test sftp -- --ignored --nocapture a_real_openssh_server || {
    echo "--- the server's log"
    cat "$work/log"
    exit 1
  }
done
