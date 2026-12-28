#!/usr/bin/env bash
# Runs FTP over TLS against a real FTP server (Linux): vsftpd, started by this script on
# 127.0.0.1 with "require_ssl_reuse", which refuses every data connection that isn't resumed
# from the TLS session of the control connection. The tests that run everywhere use a server
# made of the client's own TLS library; this one says whether a server that many people have
# understands it too, and whether this computer's certificate store is asked.
#
# Unlike the SFTP script this one changes the computer it runs on, with sudo: it makes a user
# to log in as and puts a certificate authority of its own into the system's store (both are
# removed at the end). So it only runs where CI is set (GitHub's servers), or when told to:
#
#   scripts/ftps-vsftpd-test.sh [--on-this-computer]     needs vsftpd and openssl
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"

[ -n "${CI:-}" ] || [ "${1:-}" = "--on-this-computer" ] || { echo "This script adds a user and a certificate authority with sudo: say --on-this-computer to run it here"; exit 1; }
vsftpd=$(command -v vsftpd || echo /usr/sbin/vsftpd)
[ -x "$vsftpd" ] || { echo "There is no vsftpd on this computer"; exit 1; }
sudo systemctl stop vsftpd 2>/dev/null || true # the package starts one of its own on port 21

work=$(mktemp -d)
chmod 755 "$work"
port=${FTPS_TEST_PORT:-2121}
user=catamaranftp
password="pw-$RANDOM-$RANDOM"
ca=/usr/local/share/ca-certificates/catamaran-test-ca.crt
stop() { sudo pkill -f "vsftpd $work/" 2>/dev/null || true; }
trap 'stop; sudo userdel -r "$user" 2>/dev/null || true; sudo rm -f "$ca"; sudo update-ca-certificates >/dev/null 2>&1 || true; sudo rm -rf "$work"' EXIT

sudo mkdir -p /var/run/vsftpd/empty # where vsftpd locks itself in before the login
sudo useradd -m -s /bin/bash "$user"
echo "$user:$password" | sudo chpasswd
home=$(getent passwd "$user" | cut -d: -f6)

# A certificate authority, and a certificate for "localhost" that it has signed.
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=Catamaran test authority" -keyout "$work/ca.key" -out "$work/ca.crt" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=localhost" -keyout "$work/server.key" -out "$work/server.csr" 2>/dev/null
printf 'subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n' > "$work/ext"
openssl x509 -req -in "$work/server.csr" -CA "$work/ca.crt" -CAkey "$work/ca.key" -CAcreateserial -days 2 -extfile "$work/ext" -out "$work/server.crt" 2>/dev/null

# For a server that stops at TLS 1.2: vsftpd has no setting of its own for that in every
# version, so its TLS library is told.
cat > "$work/tls12.cnf" <<CONFIG
openssl_conf = all
[all]
ssl_conf = ssl
[ssl]
system_default = defaults
[defaults]
MaxProtocol = TLSv1.2
CONFIG

# Starts vsftpd with the TLS versions named ("1.2", or "1.2 1.3").
serve() {
  stop
  sudo rm -f "$work/vsftpd.conf"
  cat > "$work/vsftpd.conf" <<CONFIG
listen=YES
listen_address=127.0.0.1
listen_port=$port
background=NO
anonymous_enable=NO
local_enable=YES
write_enable=YES
local_umask=022
seccomp_sandbox=NO
pam_service_name=vsftpd
pasv_min_port=30000
pasv_max_port=30200
ssl_enable=YES
force_local_logins_ssl=YES
force_local_data_ssl=YES
require_ssl_reuse=YES
ssl_sslv2=NO
ssl_sslv3=NO
ssl_tlsv1=YES
ssl_ciphers=HIGH
rsa_cert_file=$work/server.crt
rsa_private_key_file=$work/server.key
xferlog_enable=YES
xferlog_std_format=NO
log_ftp_protocol=YES
debug_ssl=YES
vsftpd_log_file=$work/log
CONFIG
  sudo chown root "$work/vsftpd.conf" # vsftpd reads only a file of the user it runs as
  case "$1" in *1.3*) tls_conf= ;; *) tls_conf="$work/tls12.cnf" ;; esac
  start && return
  echo "vsftpd didn't start: $(cat "$work/out")"
  exit 1
}

# Starts it and waits for its port. What vsftpd has to say before that it writes to its
# standard input, of all places: so that is the file too.
start() {
  : > "$work/out"
  sudo env ${tls_conf:+OPENSSL_CONF="$tls_conf"} "$vsftpd" "$work/vsftpd.conf" 0<> "$work/out" 1>&0 2>&0 &
  for _ in $(seq 30); do
    (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && return 0
    sleep 0.1
  done
  stop
  return 1
}

# $1: what this run is; $2: "ask" or "system" (see the test); $3: the TLS version it must be.
try() {
  echo "--- $1"
  sudo truncate -s 0 "$work/log" 2>/dev/null || true
  CATAMARAN_FTPS_SERVER="localhost:$port" CATAMARAN_FTPS_USER="$user" CATAMARAN_FTPS_PASSWORD="$password" \
    CATAMARAN_FTPS_DIR="$home" CATAMARAN_FTPS_TRUSTED="$2" \
    cargo test -p catamaran-core --test ftps -- --ignored --nocapture a_real_server || {
    echo "--- the server's log"
    sudo cat "$work/log" | tail -150
    exit 1
  }
  # What the server saw: the TLS versions, and how many connections went on from a session.
  sudo grep -o "SSL version: [^,]*" "$work/log" | sort | uniq -c || true
  echo "connections that went on from a session: $(sudo grep -c ", reused" "$work/log" || true), new sessions: $(sudo grep -c "not reused" "$work/log" || true), refused for being new: $(sudo grep -c -i "session reuse required" "$work/log" || true)"
  sudo grep -q "SSL version: $3" "$work/log" || { echo "This run was to be $3 and wasn't; the end of the server's log:"; sudo tail -40 "$work/log"; exit 1; }
}

serve "1.2 1.3"
try "TLS 1.3, a certificate that this computer doesn't know: the question" ask TLSv1.3
sudo cp "$work/ca.crt" "$ca"
sudo update-ca-certificates > /dev/null
try "TLS 1.3, a certificate that this computer's store vouches for" system TLSv1.3
serve "1.2"
try "TLS 1.2, the same" system TLSv1.2
