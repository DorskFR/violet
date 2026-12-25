# Scanning

violet scans straight from SANE network daemons (`saned`) into the inbox of the person who
scans: no other app sits in between. Plug the scanner into any machine that runs `saned` (a
Linux box, a Mac), and the Scan page lists it. Pages are collected in a scan session, which only
its creator sees; Finish puts them in their inbox (`users/<name>/inbox/`) as one PDF, and that
PDF is read, split and filed in their library like an upload, with them as uploader.

The scanners are shared: an admin lists the machines in Settings, Scanners (`host[:port]`, one
per line, port 6566 when left out), for every user; the list is kept in `.scanners.json` at the
root, next to the users file. violet connects to those
machines only. Each time the Scan page opens it asks all of them at once and waits two seconds
for a connection and a few more for the device list, so a laptop that sleeps shows up as
unreachable instead of holding the page.

## What saned needs to allow

A scan uses two TCP connections from violet to the scanner's machine:

1. the control connection, to port 6566;
2. the image, to a data port that saned picks for each scan and announces on the control
   connection.

Without configuration the data port is any free port, which no firewall or Kubernetes
NetworkPolicy can allow ahead of time. Pin it in `saned.conf`:

```
data_portrange = 10000 - 10010
```

Each scan in progress takes one port of the range, so a few ports are plenty. Then allow
TCP 6566 and 10000-10010 from violet to the machine. For violet in Kubernetes, an egress rule
along these lines (one `ipBlock` per scanner machine):

```yaml
egress:
  - to:
      - ipBlock:
          cidr: 192.168.1.20/32
    ports:
      - protocol: TCP
        port: 6566
      - protocol: TCP
        port: 10000
        endPort: 10010
```

The machine's `saned.conf` must also list the address violet connects from (the node's
address when the cluster masquerades pod traffic, else the pod network) or saned closes the
connection at once; violet then says "is this machine allowed in its saned.conf?".

violet does not send a saned username and password: a backend listed in `saned.users` is
refused with a message that says so. Leave `saned.users` empty and restrict access with the
access list and the firewall instead.

## Canon CanoScan LiDE 400

The LiDE 400 is driven by the `pixma` backend (sane-backends 1.0.28 or later). Check on the
machine it is plugged into:

```sh
scanimage -L
# device `pixma:04A91912_…' is a CANON CanoScan LiDE 400 flatbed scanner
```

`pixma` must not be commented out in `dll.conf` (it is enabled by default). The scanner offers
Color, Gray and Lineart; violet offers resolutions up to 600 dpi (300 by default), which keeps
a full A4 page in colour under the 160 MB a page may take.

## Linux (Debian, Ubuntu)

```sh
sudo apt install sane-utils libsane1
sudo -u saned scanimage -L          # the saned user must see the scanner
```

`sane-utils` brings `saned` and a socket unit that starts one `saned` per connection:

```sh
sudo systemctl enable --now saned.socket
```

Edit `/etc/sane.d/saned.conf`:

```
data_portrange = 10000 - 10010
192.168.1.0/24
```

The access list takes host names, addresses and CIDR blocks; connections from the machine
itself are always allowed. Nothing needs restarting: each connection starts a new `saned`
that reads the file. If `saned` cannot see the scanner, add its user to the group that owns
the USB device (`scanner` on Debian):

```sh
sudo usermod -aG scanner saned
```

With a firewall, for example `ufw`:

```sh
sudo ufw allow from 192.168.1.0/24 to any port 6566 proto tcp
sudo ufw allow from 192.168.1.0/24 to any port 10000:10010 proto tcp
```

Prefer the socket unit (or inetd) to `saned -l`: in sane-backends 1.2.1 the standalone mode
can abort on its first connection while it registers with Avahi.

## macOS

Homebrew's `sane-backends` includes `saned` and the `pixma` backend:

```sh
brew install sane-backends
scanimage -L
```

Its configuration is in `$(brew --prefix)/etc/sane.d/` (`/opt/homebrew/etc/sane.d` on Apple
silicon, `/usr/local/etc/sane.d` on Intel). Put the same two kinds of lines in `saned.conf`:

```
data_portrange = 10000 - 10010
192.168.1.0/24
```

launchd then runs `saned` inetd-style, one process per connection, like the systemd socket.
Save as `/Library/LaunchDaemons/org.sane-project.saned.plist` (with `/usr/local` instead of
`/opt/homebrew` on Intel):

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>org.sane-project.saned</string>
	<key>ProgramArguments</key>
	<array>
		<string>/opt/homebrew/sbin/saned</string>
	</array>
	<key>EnvironmentVariables</key>
	<dict>
		<key>SANE_CONFIG_DIR</key>
		<string>/opt/homebrew/etc/sane.d</string>
	</dict>
	<key>Sockets</key>
	<dict>
		<key>Listeners</key>
		<dict>
			<key>SockServiceName</key>
			<string>6566</string>
			<key>SockType</key>
			<string>stream</string>
		</dict>
	</dict>
	<key>inetdCompatibility</key>
	<dict>
		<key>Wait</key>
		<false/>
	</dict>
</dict>
</plist>
```

```sh
sudo chown root:wheel /Library/LaunchDaemons/org.sane-project.saned.plist
sudo launchctl bootstrap system /Library/LaunchDaemons/org.sane-project.saned.plist
```

If the macOS firewall is on, let `saned` accept connections:

```sh
sudo /usr/libexec/ApplicationFirewall/socketfilterfw --add /opt/homebrew/sbin/saned
sudo /usr/libexec/ApplicationFirewall/socketfilterfw --unblockapp /opt/homebrew/sbin/saned
```

A Mac that sleeps does not answer; wake it, then refresh the Scan page.

## Trying it without a scanner

The `test` backend of sane-backends makes fake devices (`test:0`, `test:1`). Enable it by
adding `test` to `dll.conf` on the saned machine; it scans an 80 × 100 mm page in Gray or
Color, and violet's integration tests scan from it through a real `saned` when one is
installed.

## Limits

A session holds at most 100 pages and 256 MB, for one hour after its last page; a page may
take 160 MB as it comes from the scanner and up to ten minutes. Sessions live in memory: a
restart drops the pages not yet sent to the inbox. Gray and colour pages are stored as JPEG,
lineart as 1-bit images, each page of the PDF the size it was scanned at. The browser remembers
its open scan: leaving the Scan page and coming back within the hour shows the pages again.
