#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
build=${1:-$here/../target/release}
prefix=${PREFIX:-/usr}
d=${DESTDIR:-}

install -Dm755 "$build/skipwave" "$d$prefix/bin/skipwave"
install -Dm755 "$build/skipwave-monitor" "$d$prefix/bin/skipwave-monitor"
install -Dm755 "$build/skipwave-keygen" "$d$prefix/bin/skipwave-keygen"
install -Dm644 "$here/man/skipwave.1" "$d$prefix/share/man/man1/skipwave.1"
install -Dm644 "$here/man/skipwave-monitor.1" "$d$prefix/share/man/man1/skipwave-monitor.1"
install -Dm644 "$here/man/skipwave-keygen.1" "$d$prefix/share/man/man1/skipwave-keygen.1"
for u in system/skipwave@.service user/skipwave.service; do
	install -d "$d/usr/lib/systemd/${u%/*}"
	sed "s#/usr/bin/skipwave#$prefix/bin/skipwave#" "$here/systemd/${u#*/}" >"$d/usr/lib/systemd/$u"
	chmod 644 "$d/usr/lib/systemd/$u"
done
install -Dm644 "$here/sysusers.d/skipwave.conf" "$d/usr/lib/sysusers.d/skipwave.conf"
install -Dm644 "$here/udev/60-skipwave-ptt.rules" "$d/usr/lib/udev/rules.d/60-skipwave-ptt.rules"
install -Dm644 "$here/skipwave.conf.example" "$d$prefix/share/doc/skipwave/skipwave.conf.example"
install -d "$d/etc/skipwave"
