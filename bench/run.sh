#!/bin/sh
# Raven, C va Python vaqtlarini solishtiradi. Bir daqiqacha davom etadi.
# Muhit: CC (standart clang), RUNS (standart 7). Ikkala tomonda ham bir xil C kompilyatori va -O2.
cd "$(dirname "$0")/.." && exec python3 bench/run.py "$@"
