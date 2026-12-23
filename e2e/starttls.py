"""A STARTTLS front for the test mail server, with its own self-signed certificate, as Proton
Bridge has one. IMAP on 3144, SMTP on 3587. Used by crates/core/tests/local_tls.rs."""
import os, socket, ssl, subprocess, tempfile, threading


def certificate():
    d = tempfile.mkdtemp(prefix="simple-mail-cert.")
    key, cert = os.path.join(d, "key.pem"), os.path.join(d, "cert.pem")
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=127.0.0.1",
                    "-addext", "subjectAltName=IP:127.0.0.1", "-keyout", key, "-out", cert], check=True, capture_output=True)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert, key)
    for f in (key, cert):
        os.remove(f)
    os.rmdir(d)
    return context


def line(sock):
    out = b""
    while not out.endswith(b"\n"):
        c = sock.recv(1)
        if not c:
            raise ConnectionError
        out += c
    return out


def pipe(a, b):
    try:
        while data := a.recv(65536):
            b.sendall(data)
    except (OSError, ValueError):
        pass
    for s in (a, b):
        try:
            s.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass


def serve(client, context, upstream_port):
    if upstream_port == 3025:
        client.sendall(b"220 front\r\n")
        line(client)  # EHLO
        client.sendall(b"250-front\r\n250 STARTTLS\r\n")
        line(client)  # STARTTLS
        client.sendall(b"220 go ahead\r\n")
    else:
        client.sendall(b"* OK front\r\n")
        tag = line(client).split()[0]
        client.sendall(tag + b" OK go ahead\r\n")
    secure = context.wrap_socket(client, server_side=True)
    upstream = socket.create_connection(("127.0.0.1", upstream_port))
    line(upstream)  # its greeting: the client has had one
    threading.Thread(target=pipe, args=(upstream, secure), daemon=True).start()
    pipe(secure, upstream)


def listen(port, upstream, context):
    server = socket.create_server(("127.0.0.1", port))

    def accept():
        while True:
            client, _ = server.accept()
            threading.Thread(target=lambda c=client: serve(c, context, upstream), daemon=True).start()

    threading.Thread(target=accept, daemon=True).start()


context = certificate()
listen(3144, 3143, context)
listen(3587, 3025, context)
print("ready", flush=True)
threading.Event().wait()
