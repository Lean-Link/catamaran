"""A little FTP server for trying Net > FTP by hand, on 127.0.0.1 only.

    python scripts/ftp-test-server.py <folder> [port] [cert.pem key.pem]

User "me", password "secret". With a certificate it wants TLS (AUTH TLS) before the login. A
certificate for tests (Git for Windows has openssl):

    openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=localhost -keyout key.pem -out cert.pem

Needs only Python's standard library. The automated tests have a server of their own
(src-tauri/core/tests/support/ftpd.rs).
"""
import datetime, os, socket, socketserver, ssl, sys

ROOT = os.path.abspath(sys.argv[1])
PORT = int(sys.argv[2]) if len(sys.argv) > 2 else 2121
TLS = None
if len(sys.argv) > 4:
    TLS = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    TLS.load_cert_chain(sys.argv[3], sys.argv[4])


class Guest(socketserver.BaseRequestHandler):
    def say(self, text):
        self.request.sendall((text + "\r\n").encode())

    def lines(self):
        buf = b""
        while True:
            while b"\n" not in buf:
                got = self.request.recv(4096)
                if not got:
                    return
                buf += got
            line, buf = buf.split(b"\n", 1)
            yield line.rstrip(b"\r").decode("utf-8", "replace")

    def real(self, path):
        full = path if path.startswith("/") else f"{self.dir}/{path}"
        return os.path.join(ROOT, *[p for p in full.split("/") if p not in ("", ".", "..")])

    def data(self):
        self.say("150 here")
        s = self.listener.accept()[0]
        self.listener.close()
        return TLS.wrap_socket(s, server_side=True) if TLS else s

    def close(self, s):
        if TLS:
            try:
                s = s.unwrap()
            except (OSError, ssl.SSLError):
                pass
        s.close()

    def handle(self):
        self.dir, secure, known, source = "/", not TLS, False, None
        self.say("220 test server")
        for line in self.lines():
            print("<", "PASS ***" if line.startswith("PASS") else line, flush=True)
            cmd, _, arg = line.partition(" ")
            try:
                if cmd == "AUTH" and TLS:
                    self.say("234 go")
                    self.request = TLS.wrap_socket(self.request, server_side=True)
                    secure = True
                elif not secure:
                    self.say("530 TLS first")
                elif cmd == "USER":
                    self.say("331 password")
                elif cmd == "PASS":
                    known = arg == "secret"
                    self.say("230 welcome" if known else "530 wrong")
                elif cmd == "QUIT":
                    return self.say("221 bye")
                elif not known:
                    self.say("530 log in")
                elif cmd == "FEAT":
                    self.say("211-Features\r\n UTF8\r\n MLST type*;size*;modify*;\r\n211 end")
                elif cmd in ("PBSZ", "PROT", "TYPE", "OPTS", "NOOP"):
                    self.say("200 fine")
                elif cmd == "PWD":
                    self.say(f'257 "{self.dir}"')
                elif cmd == "CWD":
                    if not os.path.isdir(self.real(arg)):
                        self.say("550 no such folder")
                    else:
                        self.dir = arg
                        self.say("250 there")
                elif cmd == "EPSV":
                    self.listener = socket.create_server(("127.0.0.1", 0))
                    self.say(f"229 Extended Passive Mode (|||{self.listener.getsockname()[1]}|)")
                elif cmd == "MLSD":
                    s = self.data()
                    for e in os.scandir(self.real("")):
                        t = datetime.datetime.fromtimestamp(e.stat().st_mtime, datetime.timezone.utc)
                        s.sendall(f"type={'dir' if e.is_dir() else 'file'};size={e.stat().st_size};modify={t:%Y%m%d%H%M%S}; {e.name}\r\n".encode())
                    self.close(s)
                    self.say("226 done")
                elif cmd == "RETR":
                    with open(self.real(arg), "rb") as f:
                        s = self.data()
                        while block := f.read(65536):
                            s.sendall(block)
                    self.close(s)
                    self.say("226 done")
                elif cmd == "STOR":
                    with open(self.real(arg), "wb") as f:
                        s = self.data()
                        while block := s.recv(65536):
                            f.write(block)
                    self.close(s)
                    self.say("226 done")
                elif cmd == "SIZE":
                    self.say(f"213 {os.path.getsize(self.real(arg))}")
                elif cmd in ("MKD", "RMD", "DELE"):
                    {"MKD": os.mkdir, "RMD": os.rmdir, "DELE": os.remove}[cmd](self.real(arg))
                    self.say("250 done")
                elif cmd == "RNFR":
                    source = self.real(arg)
                    self.say("350 to")
                elif cmd == "RNTO":
                    os.rename(source, self.real(arg))
                    self.say("250 done")
                else:
                    self.say("502 not here")
            except OSError as e:
                print("!", e, flush=True)
                self.say("550 can't")


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True
    allow_reuse_address = False


print(f"ftp://127.0.0.1:{PORT} serves {ROOT}{' with TLS' if TLS else ''}", flush=True)
Server(("127.0.0.1", PORT), Guest).serve_forever()
