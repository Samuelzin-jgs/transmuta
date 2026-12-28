"""Reads an address, or downloads it to a file and checks it: update.py URL [FILE SIZE SHA256]. Prints the percentage."""
import hashlib, os, ssl, sys, urllib.request

context = ssl.create_default_context()
# Python looks only where Debian has the certificates.
for known in ("/etc/pki/tls/certs/ca-bundle.crt", "/etc/ssl/ca-bundle.pem", "/etc/ssl/cert.pem"):
    if os.path.exists(known):
        context.load_verify_locations(known)
        break
with urllib.request.urlopen(urllib.request.Request(sys.argv[1], headers={"User-Agent": "Transmuta"}), timeout=30, context=context) as answer:
    if len(sys.argv) == 2:
        sys.stdout.buffer.write(answer.read())
        sys.exit()
    path, size, wanted = sys.argv[2], int(sys.argv[3]), sys.argv[4]
    seen, done, last = hashlib.sha256(), 0, -1
    with open(path, "wb") as out:
        while part := answer.read(1 << 20):
            out.write(part)
            seen.update(part)
            done += len(part)
            if done * 100 // size != last:
                last = done * 100 // size
                print(last, flush=True)
if done != size or seen.hexdigest() != wanted:
    sys.exit("The download arrived damaged. Try again.")
