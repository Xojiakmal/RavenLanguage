#!/bin/sh
# `sql` modulini haqiqiy serverlarda sinaydi: tests/run/std_sql.rv natijasi uchala bazada bir xil bo'lishi kerak.
# Docker, libpq va libmariadb kerak (raven oldindan qurilgan bo'lsin). Serverlar vaqtinchalik, oxirida o'chiriladi.
cd "$(dirname "$0")/.." || exit 1
tmp=$(mktemp -d)
id=$$
trap 'docker rm -f raven-pg-$id raven-my-$id raven-maria-$id >/dev/null 2>&1; rm -rf "$tmp"' EXIT
trap 'exit 1' INT TERM
compiler/target/release/raven build tests/run/std_sql.rv -o "$tmp/sinov" || exit 1
compiler/target/release/raven build tests/listen.rv -o "$tmp/listen" || exit 1

# nom, obraz, ichki port, manzil (PORT almashtiriladi), docker sozlamalari
one() {
    name=$1 image=$2 port=$3 url=$4
    shift 4
    docker run -d --name "raven-$name-$id" -p "127.0.0.1::$port" "$@" "$image" >/dev/null || return 1
    host=$(docker port "raven-$name-$id" "$port/tcp" | sed 's/.*://')
    # Server birinchi yoqilganda o'zini sozlab, qayta yonadi: ketma-ket ikki marta ulanishi kutiladi.
    n=0 good=0
    while [ $n -lt 90 ] && [ $good -lt 2 ]; do
        sleep 1
        n=$((n + 1))
        SQL_URL=$(echo "$url" | sed "s/PORT/$host/") "$tmp/sinov" >"$tmp/$name" 2>&1
        if [ "$(tail -n 1 "$tmp/$name")" = tamom ]; then good=$((good + 1)); else good=0; fi
    done
    if [ "$name" = pg ]; then
        SQL_URL=$(echo "$url" | sed "s/PORT/$host/") "$tmp/listen" >"$tmp/heard" 2>&1
        diff tests/listen.out "$tmp/heard" || { echo "listen: FARQ BOR"; return 1; }
    fi
    if diff tests/run/std_sql.out "$tmp/$name"; then echo "$name: o'tdi"; else echo "$name: FARQ BOR" && return 1; fi
}

one pg postgres:18 5432 "postgres://postgres:sinov@127.0.0.1:PORT/postgres" -e POSTGRES_PASSWORD=sinov & a=$!
one my mysql:9.7 3306 "mysql://root:sinov@127.0.0.1:PORT/sinov" -e MYSQL_ROOT_PASSWORD=sinov -e MYSQL_DATABASE=sinov & b=$!
one maria mariadb:lts 3306 "mysql://root:sinov@127.0.0.1:PORT/sinov" -e MARIADB_ROOT_PASSWORD=sinov -e MARIADB_DATABASE=sinov & c=$!
code=0
for p in $a $b $c; do wait "$p" || code=1; done
exit $code
