#!/usr/bin/env bash
set -euo pipefail
umask 077
die() { printf '%s\n' "$*" >&2; exit 1; }
progress() { printf 'PVPN_STATUS:%s\n' "$1" >&2; }
export LC_ALL=C DEBIAN_FRONTEND=noninteractive

progress "Checking server requirements"
[[ $EUID == 0 ]] || die 'Run as root or use sudo.'
endpoint=${1:-}
port=${2:-51820}
action=${3:-install}
[[ $endpoint =~ ^[a-zA-Z0-9][a-zA-Z0-9.-]*$ ]] || die 'Enter a public IPv4 address or hostname.'
[[ $port =~ ^[1-9][0-9]{0,4}$ && $port -le 65535 ]] || die 'Invalid UDP port.'
[[ -d /run/systemd/system && -x /usr/bin/apt-get ]] || die 'Debian or Ubuntu with systemd is required.'
exec 9>/run/wg-personal.lock
flock -n 9 || die 'Another setup is running.'

base=/etc/wireguard
conf=$base/wg-personal.conf
profile=$base/clients/Personal.conf
unit=wg-quick@wg-personal
state=$base/.personal-state
ready() {
    wg show wg-personal >/dev/null
    echo "Ready: $endpoint:$port/UDP. Allow this port in your provider firewall."
    if [[ $action == export ]]; then
        progress "Retrieving WireGuard profile"
        printf '\036'
        base64 -w0 "$profile"
        printf '\037\n'
    else
        echo "Profile: $profile"
    fi
}
if [[ $action == uninstall ]]; then
    exec </dev/null
    if [[ ! -f $conf ]] || ! grep -Fxq '# personal-vpn-v1' "$conf"; then
        die 'No managed VPN found'
    fi
    pub=$(awk '/^PublicKey = / {print $3; exit}' "$profile")
    progress "Stopping WireGuard"
    systemctl disable --now "$unit"
    progress "Restoring network settings and removing keys"
    if [[ -f $state ]] && grep -qx 'forward=0' "$state"; then
        sysctl -q -w net.ipv4.ip_forward=0
    fi
    rm -f "$conf" "$profile"
    rmdir "$base/clients" 2>/dev/null || true
    if [[ -f $state ]] && grep -qx 'tools=new' "$state" &&
        ! compgen -G "$base/*.conf" >/dev/null && [[ -z $(wg show interfaces) ]]; then
        if [[ $(apt-get -s remove wireguard-tools | awk '/^Remv / {print $2}') == wireguard-tools ]]; then
            progress "Removing WireGuard tools"
            apt-get -y remove wireguard-tools || echo 'WireGuard tools retained.'
        fi
    fi
    rm -f "$state"
    echo 'WireGuard Server removed, shared networking packages were retained'
    printf '\036%s\037\n' "$(printf %s "$pub" | base64 -w0)"
    exit 0
fi
[[ $action == install || $action == export ]] || die 'Unknown action.'
previous=
if [[ -e $conf || -e $profile ]]; then
    if [[ ! -s $conf || ! -s $profile || ! -s $state ]] || ! grep -Fxq '# personal-vpn-v1' "$conf"; then
        die 'Unrecognized or incomplete configuration, existing files were preserved'
    fi
    previous=$(awk '/^PublicKey = / {print $3; exit}' "$profile")
    [[ -n $previous ]] || die 'Missing server key'
fi
# Let the Windows app check its destination and confirm rotation before changes.
if [[ $action == export ]]; then
    printf 'PVPN_PROFILE:%s\n' "$previous" >&2
    IFS= read -r decision && [[ $decision == proceed ]] || exit 1
fi
exec </dev/null

tools=new
if [[ -z $previous ]]; then
    if command -v wg >/dev/null; then tools=existing; fi
    progress "Updating package lists"
    apt-get update -qq
    progress "Installing WireGuard and networking tools"
    apt-get install -y --no-install-recommends wireguard-tools iproute2 iptables procps
fi
progress "Checking routes, UDP port and firewall"
wan=$(ip -4 route get 1.1.1.1 | awk 'NR==1 {for(i=1;i<NF;i++) if($i=="dev") print $(i+1)}')
[[ $wan =~ ^[a-zA-Z0-9_.-]+$ ]] || die 'No outbound IPv4 interface found.'
ip link add "wgp$$" type wireguard || die 'This VPS does not support kernel WireGuard.'
ip link del "wgp$$"
iptables -w -t nat -S >/dev/null
iptables -w -S >/dev/null

mkdir -p "$base/clients"
chmod 700 "$base" "$base/clients"
tmp=$(mktemp -d "$base/.personal.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
progress "Generating WireGuard keys and configuration"
server=$(wg genkey)
client=$(wg genkey)
server_pub=$(wg pubkey <<<"$server")
client_pub=$(wg pubkey <<<"$client")
psk=$(wg genpsk)

cat >"$tmp/wg-personal.conf" <<EOF
# personal-vpn-v1
[Interface]
Address = 10.77.31.1/30
ListenPort = $port
PrivateKey = $server
MTU = 1380
PreUp = sysctl -q -w net.ipv4.ip_forward=1
EOF

# Install matching cleanup hooks. Limit forwarding and NAT to this peer.
rule() {
    local table=$1
    shift
    echo "PostUp = iptables -w -t $table -I $*"
    echo "PostDown = iptables -w -t $table -D $* || true"
}
{
    rule filter INPUT -i "$wan" -p udp --dport "$port" -j ACCEPT
    rule filter FORWARD -i %i -o "$wan" -s 10.77.31.2/32 -j ACCEPT
    rule filter FORWARD -i "$wan" -o %i -d 10.77.31.2/32 -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
    rule nat POSTROUTING -s 10.77.31.2/32 -o "$wan" -j MASQUERADE
} >>"$tmp/wg-personal.conf"

cat >>"$tmp/wg-personal.conf" <<EOF

[Peer]
PublicKey = $client_pub
PresharedKey = $psk
AllowedIPs = 10.77.31.2/32
EOF

cat >"$tmp/Personal.conf" <<EOF
[Interface]
PrivateKey = $client
Address = 10.77.31.2/32, fd77:31::2/128
DNS = 1.1.1.1, 1.0.0.1
MTU = 1380

[Peer]
PublicKey = $server_pub
PresharedKey = $psk
Endpoint = $endpoint:$port
AllowedIPs = 0.0.0.0/0, ::/0
PersistentKeepalive = 25
EOF

wg-quick strip "$tmp/wg-personal.conf" >/dev/null
wg-quick strip "$tmp/Personal.conf" >/dev/null
if [[ -n $previous ]]; then
    progress "Regenerating the existing VPN"
    cp -p "$conf" "$tmp/old-server"
    cp -p "$profile" "$tmp/old-client"
    active=no
    if systemctl is-active --quiet "$unit"; then active=yes; fi
    rollback() {
        trap - EXIT
        progress "Restoring the previous VPN"
        systemctl stop "$unit" || true
        mv "$tmp/old-server" "$conf"
        mv "$tmp/old-client" "$profile"
        if [[ $active == yes ]]; then systemctl start "$unit"; fi
        rm -rf "$tmp"
    }
    trap rollback EXIT
    systemctl stop "$unit"
fi
if ip link show wg-personal &>/dev/null; then die 'wg-personal is in use.'; fi
[[ -z $(ss -H -lun "sport = :$port") ]] || die "UDP $port is in use, choose another port"
[[ -z $(ip -4 route show match 10.77.31.0/30 | grep -v '^default ' || true) &&
   -z $(ip -4 route show root 10.77.31.0/30) ]] || die 'Subnet 10.77.31.0/30 is in use.'
mv "$tmp/wg-personal.conf" "$conf"
mv "$tmp/Personal.conf" "$profile"
if [[ -z $previous ]]; then
    printf 'tools=%s\nforward=%s\n' "$tools" "$(sysctl -n net.ipv4.ip_forward)" >"$state"
fi
progress "Starting WireGuard"
systemctl enable --now "$unit" || die "Check journalctl -u $unit -n 40"
ready
trap 'rm -rf "$tmp"' EXIT
