{ pkgs, address }:

# For the pooler, and for the client that connects as nixsmith.
pkgs.runCommand "certificates" { nativeBuildInputs = [ pkgs.openssl ]; } ''
  mkdir "$out"
  cd "$out"
  openssl req -x509 -newkey rsa:2048 -noenc -days 36500 -subj /CN=tests -keyout ca.key -out ca.crt

  sign() {
    openssl genrsa -traditional -out "$1.key" 2048
    openssl req -new -key "$1.key" -subj "/CN=$2" -out request
    printf 'basicConstraints=CA:FALSE\nsubjectAltName=%s\n' "$3" > extensions
    openssl x509 -req -in request -CA ca.crt -CAkey ca.key -days 36500 \
      -extfile extensions -out "$1.crt"
    rm request extensions
  }
  sign server pooler IP:${address}
  sign client nixsmith DNS:nixsmith
''
