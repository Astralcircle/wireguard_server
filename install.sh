#!/usr/bin/env bash
set -euo pipefail
umask 077
export LC_ALL=C DEBIAN_FRONTEND=noninteractive

# Only framed replies go to the app. Never mix package output with profiles.
exec 3>&1 >/dev/null
die() { printf '%s\n' "$*" >&2; exit 1; }
progress() { printf 'PVPN_STATUS:%s\n' "$1" >&2; }
reply() { printf '\nPVPN_%s:%s\n' "$1" "$2" >&3; }
reject() { reply ERROR "$1"; exit 0; }

[[ $EUID == 0 ]] || die 'Run as root or use sudo'
[[ -d /run/systemd/system && -x /usr/bin/apt-get ]] || die 'Debian or Ubuntu with systemd is required'
endpoint=${1:-}
port=${2:-51820}
action=${3:-install}
[[ $endpoint =~ ^[a-zA-Z0-9][a-zA-Z0-9.-]*$ ]] || die 'Invalid endpoint'
[[ $port =~ ^[1-9][0-9]{0,4}$ && $port -le 65535 ]] || die 'Invalid UDP port'
base=/etc/wireguard
conf=$base/wg-personal.conf
clients=$base/clients
state=$base/.personal-state
unit=wg-quick@wg-personal
subnet=10.77.31.0/24
marker='# personal-vpn'

managed_config() {
    [[ -f $conf ]] && grep -Exq "$marker(-v[0-9]+)?" "$conf" &&
        grep -Fxq 'Address = 10.77.31.1/24' "$conf" && grep -q '^# Endpoint = ' "$conf"
}

managed() {
    if [[ ! -s $state || ! -d $clients ]] || ! managed_config; then
        die 'No managed VPN found on this server'
    fi
}

# Read only public metadata from the canonical config, including a peer identity
# so another session cannot revoke a replacement device with the same name.
devices() {
    awk '/^# Device = / {name=$4}
         /^PublicKey = / {key=$3}
         /^AllowedIPs = / {split($3, a, "[./]"); print name, a[4], key}' "$conf"
}
list() {
    local data
    data=$(devices | base64 -w0)
    reply LIST "$data"
}

validate_name() {
    [[ $1 =~ ^[a-zA-Z0-9][a-zA-Z0-9_-]{0,14}$ ]] || reject 'Invalid device name'
    [[ ! ${1^^} =~ ^(CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9])$ ]] || reject 'Reserved Windows file name'
}

rule() {
    local table=$1
    shift
    echo "PostUp = iptables -w -t $table -I $*"
    echo "PostDown = iptables -w -t $table -D $* || true"
}

new_peer() {
    local name=$1 number=$2 address=$3 client public psk
    client=$(wg genkey)
    public=$(wg pubkey <<<"$client")
    psk=$(wg genpsk)
    cat >>"$tmp/wg-personal.conf" <<EOF

[Peer]
# Device = $name
PublicKey = $public
PresharedKey = $psk
AllowedIPs = 10.77.31.$number/32
EOF
    cat >"$tmp/client.conf" <<EOF
[Interface]
PrivateKey = $client
Address = 10.77.31.$number/32, fd77:31::$number/128
DNS = 1.1.1.1, 1.0.0.1

[Peer]
PublicKey = $server_pub
PresharedKey = $psk
Endpoint = $address
AllowedIPs = 0.0.0.0/0, ::/0
PersistentKeepalive = 25
EOF
    wg-quick strip "$tmp/client.conf"
}

restore_forwarding() {
    if [[ -f $state ]] && grep -qx 'forward=0' "$state"; then
        sysctl -q -w net.ipv4.ip_forward=0
    fi
}

install_vpn() {
    local tools=new wan server
    if managed_config; then
        die 'Open Devices to manage the installed VPN'
    fi
    for path in "$conf" "$clients" "$state"; do
        [[ ! -e $path && ! -L $path ]] || die 'Existing WireGuard configuration left unchanged'
    done
    if command -v wg >/dev/null; then tools=existing; fi
    progress "Installing WireGuard and networking tools"
    apt-get update -qq
    apt-get install -y --no-install-recommends wireguard-tools iproute2 iptables procps
    progress "Checking routes, UDP port and firewall"
    wan=$(ip -4 route get 1.1.1.1 | awk 'NR==1 {for(i=1;i<NF;i++) if($i=="dev") print $(i+1)}')
    [[ $wan =~ ^[a-zA-Z0-9_.-]+$ ]] || die 'No outbound IPv4 interface found'
    if ip link show wg-personal &>/dev/null; then die 'wg-personal is in use'; fi
    [[ -z $(ss -H -lun "sport = :$port") ]] || die "UDP $port is in use, choose another port"
    [[ -z $(ip -4 route show match "$subnet" | grep -v '^default ' || true) &&
       -z $(ip -4 route show root "$subnet") ]] || die "Subnet $subnet is in use"
    ip link add "wgp$$" type wireguard || die 'This VPS does not support kernel WireGuard'
    ip link del "wgp$$"
    iptables -w -t nat -S
    iptables -w -S
    mkdir -p "$base"
    chmod 700 "$base"
    tmp=$(mktemp -d "$base/.personal.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    progress "Creating the VPN server"
    server=$(wg genkey)
    cat >"$tmp/wg-personal.conf" <<EOF
$marker
# Endpoint = $endpoint:$port
[Interface]
Address = 10.77.31.1/24
ListenPort = $port
PrivateKey = $server
PreUp = sysctl -q -w net.ipv4.ip_forward=1
EOF
    {
        rule filter INPUT -i "$wan" -p udp --dport "$port" -j ACCEPT
        rule filter FORWARD -i %i -o %i -j DROP
        rule filter FORWARD -i %i -o "$wan" -s "$subnet" -j ACCEPT
        rule filter FORWARD -i "$wan" -o %i -d "$subnet" -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
        rule nat POSTROUTING -s "$subnet" -o "$wan" -j MASQUERADE
    } >>"$tmp/wg-personal.conf"
    wg-quick strip "$tmp/wg-personal.conf"
    printf 'tools=%s\nforward=%s\n' "$tools" "$(sysctl -n net.ipv4.ip_forward)" >"$tmp/state"
    mkdir -m 700 "$clients"
    trap 'systemctl disable --now "$unit" || true
          restore_forwarding
          rm -f "$conf" "$state"
          rmdir "$clients"
          rm -rf "$tmp"' EXIT
    mv "$tmp/state" "$state"
    mv "$tmp/wg-personal.conf" "$conf"
    progress "Starting WireGuard"
    systemctl enable --now "$unit" || die "Check journalctl -u $unit -n 40"
    wg show wg-personal
    trap 'rm -rf "$tmp"' EXIT
    list
}

uninstall_vpn() {
    managed
    progress "Stopping WireGuard"
    systemctl disable --now "$unit"
    restore_forwarding
    while read -r name _; do
        rm -f "$clients/$name.conf"
    done < <(devices)
    rmdir "$clients" 2>/dev/null || true
    rm -f "$conf"
    if grep -qx 'tools=new' "$state" && ! compgen -G "$base/*.conf" >/dev/null && [[ -z $(wg show interfaces) ]]; then
        if [[ $(apt-get -s remove wireguard-tools | awk '/^Remv / {print $2}') == wireguard-tools ]]; then
            progress "Removing WireGuard tools"
            apt-get -y remove wireguard-tools || echo 'WireGuard tools retained' >&2
        fi
    fi
    rm -f "$state"
    reply REMOVED ok
}

rollback() {
    trap - EXIT
    if [[ $action == remove && -f $tmp/client.conf ]]; then
        mv "$tmp/client.conf" "$profile"
    elif [[ $action == add ]]; then
        rm -f "$profile"
    fi
    mv "$tmp/backup.conf" "$conf"
    wg syncconf wg-personal "$tmp/backup.stripped" || echo 'Check the running WireGuard interface' >&2
    rm -rf "$tmp"
}

# The order of the peer blocks is the display order. Moving a block or
# changing its label never needs a live WireGuard configuration update.
move_peer() {
    [[ $target == end || $target =~ ^[A-Za-z0-9+/]{43}=$ ]] || reject 'Invalid destination'
    awk -v source="$key" -v before="$target" '
        BEGIN { RS=""; ORS="\n\n" }
        NR == 1 { print; next }
        index($0, "\nPublicKey = " source "\n") { moving=$0; next }
        {
            if (index($0, "\nPublicKey = " before "\n")) insert=count+1
            blocks[++count]=$0
        }
        END {
            if (before == "end") insert=count+1
            if (!insert || !moving) exit 1
            for (i=1; i<=count+1; i++) {
                if (i==insert) print moving
                if (i<=count) print blocks[i]
            }
        }' "$conf" >"$tmp/wg-personal.conf" || reject 'Reconnect to load the updated device list'
    mv "$tmp/wg-personal.conf" "$conf"
}

rename_peer() {
    validate_name "$target"
    [[ $target != "$name" ]] || return 0
    local destination=$clients/$target.conf peers=$1
    if [[ -e $destination || -L $destination ]] || grep -i "^$target " <<<"$peers" | grep -qv "^$name "; then
        reject 'That device name is already in use'
    fi
    awk -v src="$name" -v dst="$target" '
        $0 == "# Device = " src { $0="# Device = " dst; changed++ }
        { print }
        END { if (changed!=1) exit 1 }' "$conf" >"$tmp/wg-personal.conf"
    # Keep both names pointing to the same file until the config rename commits.
    ln "$profile" "$destination"
    trap 'if [[ -f $tmp/wg-personal.conf ]]; then
              rm -f "$clients/$target.conf"
          else
              rm -f "$profile"
          fi
          rm -rf "$tmp"' EXIT
    mv "$tmp/wg-personal.conf" "$conf" || die 'Could not save the new device name'
}

change_peer() {
    local peers number address
    peers=$(devices)
    if [[ $action == add ]]; then
        [[ ! -e $profile && ! -L $profile ]] || reject 'That device name is already in use'
        if grep -qi "^$name " <<<"$peers"; then reject 'That device name is already in use'; fi
        number=$(awk '{used[$2]=1} END {for(i=2;i<=254;i++) if(!used[i]) {print i; break}}' <<<"$peers")
        [[ -n $number ]] || reject 'All 253 device addresses are in use'
    else
        if [[ ! -f $profile ]] || ! awk -v n="$name" -v k="$key" '"@"$1=="@"n && $3==k {found=1} END {exit !found}' <<<"$peers"; then
            reject 'Reconnect to load the updated device list'
        fi
        if [[ $action == export ]]; then
            local encoded
            encoded=$(base64 -w0 "$profile")
            reply PROFILE "$encoded"
            return
        fi
    fi
    tmp=$(mktemp -d "$base/.personal.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    case $action in
        rename) rename_peer "$peers"; list; return ;;
        move) move_peer; list; return ;;
    esac
    cp "$conf" "$tmp/backup.conf"
    wg-quick strip "$conf" >"$tmp/backup.stripped"
    if [[ $action == add ]]; then
        address=$(awk '/^# Endpoint = / {print $4}' "$conf")
        [[ -n $address ]] || die 'Missing VPN endpoint'
        server_pub=$(wg show wg-personal public-key)
        cp "$conf" "$tmp/wg-personal.conf"
        new_peer "$name" "$number" "$address"
    else
        awk -v n="$name" 'BEGIN {RS=""; ORS="\n\n"} !index($0, "# Device = " n "\n")' "$conf" >"$tmp/wg-personal.conf"
        if grep -Fqx "PublicKey = $key" "$tmp/wg-personal.conf"; then die 'Cannot remove peer'; fi
    fi
    wg-quick strip "$tmp/wg-personal.conf" >"$tmp/new.stripped"
    trap rollback EXIT
    if [[ $action == add ]]; then
        mv "$tmp/client.conf" "$profile"
    else
        mv "$profile" "$tmp/client.conf"
    fi
    mv "$tmp/wg-personal.conf" "$conf"
    wg syncconf wg-personal "$tmp/new.stripped" || die 'Cannot update WireGuard; restoring the previous configuration'
    trap 'rm -rf "$tmp"' EXIT
    list
}

# Hold the server lock for one transaction, never while waiting for the UI.
run() (
    exec 9>/run/wg-personal.lock
    flock -n 9 || die 'Reconnect after the current VPN update finishes'
    case $action in
        install) install_vpn ;;
        uninstall) uninstall_vpn ;;
        list) managed; list ;;
        add|remove|export|rename|move)
            managed
            validate_name "$name"
            profile=$clients/$name.conf
            change_peer ;;
        *) die 'Invalid device request' ;;
    esac
)

[[ $action == install || $action == list || $action == uninstall ]] || die 'Invalid action'
run </dev/null
if [[ $action != uninstall ]]; then
    while read -r action name key target; do
        case $action in
            list|add|remove|export|rename|move) run </dev/null ;;
            quit) break ;;
            *) die 'Invalid device request' ;;
        esac
    done
fi
