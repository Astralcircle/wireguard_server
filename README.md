WireGuard Server is a portable Windows app that sets up a personal WireGuard VPN on a Debian or Ubuntu VPS and manages your devices over SSH

Download it from the [latest release](https://github.com/Astralcircle/wireguard_server/releases/latest). Allow inbound UDP port 51820 (or your chosen VPN port) in your VPS firewall. Run the app, enter the server address, SSH port and username (root or a user with sudo access), then click Install VPN and follow the prompts

After setup, click Add device to create your first profile. Click QR to scan it with the WireGuard app on your phone, or click Save to download a .conf file and import it into your WireGuard client. Keep the QR code and file private

Profiles are stored on the VPS. To manage them from any Windows PC, open Devices, enter the same SSH details and click Connect. Hover over a name and click the pencil to rename it, drag its colored bar to change the order or click the trash icon to revoke access

To remove the VPN and all device profiles from the VPS, disconnect from the VPN, open Uninstall, enter the same SSH details and click Uninstall VPN. Close the UDP port in your firewall

<img src="screenshots/install.png" alt="Install VPN" width="32%"> <img src="screenshots/devices.png" alt="Devices showing profiles for PC, Phone and Laptop" width="32%"> <img src="screenshots/uninstall.png" alt="Uninstall VPN" width="32%">
