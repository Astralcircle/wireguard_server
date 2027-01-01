#!/usr/bin/env bash
# Only run inside a fresh Debian test container with NET_ADMIN and wireguard-tools.
set -euo pipefail
[[ -f /.dockerenv && -z $(ls -A /etc/wireguard) ]] || exit 1
mkdir -p /run/systemd/system
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Exercise the real kernel, firewall and wg-quick; the container has no systemd.
cat >"$tmp/systemctl" <<'EOF'
#!/bin/bash
case "$1" in
    enable) wg-quick up wg-personal ;;
    disable) wg-quick down wg-personal ;;
    *) exit 1 ;;
esac
EOF
cat >"$tmp/sysctl" <<'EOF'
#!/bin/bash
[[ $(cat /proc/sys/net/ipv4/ip_forward) == 1 ]] || exit 1
echo 1
EOF
ln -s /bin/true "$tmp/apt-get"
chmod +x "$tmp/systemctl" "$tmp/sysctl"
export PATH="$tmp:$PATH"
app() { bash /tmp/install.sh vpn.example 51820 "$1"; }
clients=/etc/wireguard/clients
conf=/etc/wireguard/wg-personal.conf
iptables-save | grep '^-A' >"$tmp/rules" || true
app install >"$tmp/out" <<<'add Phone'
[[ $(grep -c ^PVPN_LIST: "$tmp/out") == 2 ]]
[[ $(wg show wg-personal peers | wc -l) == 2 ]]
[[ $(stat -c %a "$clients/Phone.conf") == 600 ]]
[[ $(stat -c %a "$clients") == 700 ]]
first=$(wg show wg-personal peers | head -1)
phone=$(awk '/^PrivateKey/ {print $3}' "$clients/Phone.conf" | wg pubkey)
server=$(wg show wg-personal public-key)
wg show wg-personal allowed-ips | grep -F "$phone" | grep -q '10.77.31.3/32'
# Bring up both clients on loopback. Keepalives should establish two live
# sessions without installing the client default routes or touching DNS.
for device in VPN Phone; do
    ip link add "test-$device" type wireguard
    wg-quick strip "$clients/$device.conf" | sed 's/vpn.example:/127.0.0.1:/' >"$tmp/local.conf"
    wg setconf "test-$device" "$tmp/local.conf"
    ip link set "test-$device" up
done
for _ in {1..50}; do
    if [[ $(wg show wg-personal latest-handshakes | awk '$2>0' | wc -l) == 2 ]]; then break; fi
    sleep .1
done
[[ $(wg show wg-personal latest-handshakes | awk '$2>0' | wc -l) == 2 ]]
echo 'Both peer handshakes confirmed'
if app install; then exit 1; fi
app list >"$tmp/out" <<EOF
add phone
add ../bad
remove Phone $first
export Phone $phone
quit
EOF
[[ $(grep -c ^PVPN_ERROR: "$tmp/out") == 3 ]]
grep '^PVPN_PROFILE:' "$tmp/out" | cut -d: -f2 | base64 -d | cmp - "$clients/Phone.conf"
cp "$conf" "$tmp/backup"
cat >"$tmp/wg" <<'EOF'
#!/bin/bash
if [[ $1 == syncconf && $3 == */new.stripped ]]; then exit 1; fi
exec /usr/bin/wg "$@"
EOF
chmod +x "$tmp/wg"
if app list <<<"remove Phone $phone"; then exit 1; fi
cmp "$conf" "$tmp/backup"
[[ -s $clients/Phone.conf ]]
if app list <<<'add Tablet'; then exit 1; fi
cmp "$conf" "$tmp/backup"
[[ ! -e $clients/Tablet.conf ]]
rm "$tmp/wg"
app list >"$tmp/out" <<EOF
remove Phone $phone
add Tablet
EOF
[[ $(wg show wg-personal public-key) == "$server" ]]
wg show wg-personal peers | grep -Fxq "$first"
wg show wg-personal latest-handshakes | awk -v peer="$first" '$1==peer && $2>0 {ok=1} END {exit !ok}'
ip link del test-VPN
ip link del test-Phone
if wg show wg-personal peers | grep -Fxq "$phone"; then exit 1; fi
[[ ! -e $clients/Phone.conf ]]
grep -q '10.77.31.3/32' "$clients/Tablet.conf"
wg-quick down wg-personal
wg-quick up wg-personal
[[ $(wg show wg-personal peers | wc -l) == 2 ]]
tablet=$(awk '/^PrivateKey/ {print $3}' "$clients/Tablet.conf" | wg pubkey)
app list >"$tmp/out" <<EOF
remove VPN $first
remove Tablet $tablet
add Laptop
EOF
grep -qx 'PVPN_LIST:' "$tmp/out"
grep -q '10.77.31.2/32' "$clients/Laptop.conf"
app uninstall
[[ ! -e $conf && ! -e $clients && ! -e /etc/wireguard/.personal-state ]]
iptables-save | grep '^-A' >"$tmp/after" || true
cmp "$tmp/rules" "$tmp/after"
echo 'Device lifecycle passed'
