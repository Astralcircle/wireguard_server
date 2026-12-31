WireSock Server is a Windows app that sets up a personal WireGuard VPN on a Debian or Ubuntu VPS over SSH and generates a client profile

Download it from the [latest release](https://github.com/Astralcircle/wiresock_server/releases/latest). Allow inbound UDP port `51820` (or your chosen VPN port) in your VPS provider's firewall. Run the app, enter the server address, SSH port and username (`root` or a user with `sudo` access), then click **Install VPN** and follow the prompts

Click **Import into WireSock**, then **Connect** in WireSock. Alternatively, click **Show file** and import the `.conf` profile into [WireGuard](https://www.wireguard.com/install/) on Windows, macOS, Android or iOS, or use `wg-quick` or NetworkManager on Linux. Keep the profile private and use it on one device at a time

To remove the VPN, disconnect, open **Uninstall**, enter the same SSH details and click **Uninstall VPN**. Close the UDP port in your provider's firewall

<img src="screenshots/install.png" alt="WireSock Server installation form" width="49%"> <img src="screenshots/uninstall.png" alt="WireSock Server uninstall form" width="49%">
