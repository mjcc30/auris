# Remote access: reach Auris from outside your home (#850)

By default Auris listens on your local network only, in plain HTTP. To open it
from a phone or a laptop away from home, **never forward a port of your router
to the Internet**. Pick one of the three ways below; the first one is the
recommended one.

!!! warning "Set an access token before exposing Auris"
    Without an access token, the API answers **without authentication** to every
    device that can reach it, including every device of your tailnet. Configure
    one first: *Settings → System → Access token* (or `access_token` in the
    `[settings.system]` section of `config.toml`). The *Settings → Remote
    access* section shows a **To watch** notice, with a button that jumps to the
    token setting, as long as none is set.

## 1. Tailscale (recommended)

[Tailscale](https://tailscale.com) joins your devices in a private network (a
*tailnet*) and `tailscale serve` publishes Auris over **HTTPS** to that network
only, with a real certificate. Nothing is opened on the Internet.

Auris **reads** the state of Tailscale and tells you what is missing. Since
#874 it can also do the setup for you from *Settings → Remote access*:
**install the official static binaries** into its own bin directory
(`<data_dir>/bin/`, downloaded from pkgs.tailscale.com with the published
SHA256 verified first, after a consent popup), **connect the machine**
(`tailscale up`, with the headless login URL shown in the UI) and **publish
Auris** (`tailscale serve`). Each action runs only after your click, except
the [redirect from port 80](#the-name-typed-without-https), kept in line with
the publication when Auris starts; the
manual commands below remain usable. The read-only status route
(`GET /api/remote-access`) never runs a write command.

### Once, in the Tailscale admin console

In the [admin console](https://login.tailscale.com/admin/dns), turn on
**MagicDNS** and **HTTPS Certificates** (DNS page). Without them `tailscale
serve` cannot give you an HTTPS address.

### On the machine that runs Auris

Either let the panel do it (see below), or run the steps yourself:

1. **Install Tailscale**: <https://tailscale.com/download> (or the
   **Install Tailscale** button of the panel on Linux: Auris downloads the
   official static tarball into `<data_dir>/bin/`; Windows and macOS have no
   static tarball, install them manually)
2. **Connect the machine to your tailnet**:

    ```bash
    tailscale up
    ```

3. **Publish Auris** (replace `3000` with the port Auris listens on):

    ```bash
    tailscale serve --bg --https=443 http://127.0.0.1:3000
    ```

    If port 443 already serves something else on this machine, use `8443`
    (then `10000`): the address then ends with `:8443`. The command shown in
    the settings already has the right port.

Open **Settings → Remote access**. Auris shows a status badge, the managed
binary block (version and path, with an **Install Tailscale** button that asks
for consent before downloading), the **Connect to the tailnet** and **Publish
over HTTPS** buttons, and the three steps as a numbered list with a **Copy**
button next to each command, port included. A step is ticked once it is done
on this machine. **Refresh** reads the state again after an action.

- **Install Tailscale** downloads the official static binaries (`tailscale`
  and `tailscaled`) into `<data_dir>/bin/` — Linux only, SHA256 verified
  against the `.sha256` published next to the tarball on pkgs.tailscale.com.
- **Connect to the tailnet** runs `tailscale up`. On a headless server the
  command prints a login URL: the panel shows it as a clickable link — open
  it on any device, authenticate, then click **Refresh**. Note that
  `tailscaled` must be running for `up`/`serve` to work (the tarball ships a
  systemd unit; on a server without systemd, run `tailscaled` in userspace
  mode yourself — Auris does not manage the daemon).
- **Publish over HTTPS** runs `tailscale serve --bg --https=<port>
  http://127.0.0.1:<auris_port>` on the first free HTTPS port (443, else 8443,
  else 10000), then adds the redirect from port 80
  ([below](#the-name-typed-without-https)).

#### Which port Auris takes

A port is free when no `tailscale serve` entry uses it **and** no program of
the machine answers on it at `127.0.0.1` (#963): the web interface of a NAS or
a reverse proxy on 443 keeps its port on the Tailscale name, and Auris takes
8443.

- Once published, Auris keeps its port, even if another program starts on it
  later. To move it, [switch remote access off](#switch-remote-access-off),
  then publish again.
- When the three ports are taken nothing is published, and the settings say so
  instead of showing a command.
- A program that listens only on another address of the machine, not on
  `127.0.0.1`, is not seen. Check the port yourself in that case.

#### States

| Badge (state) | Meaning | What to do |
|---|---|---|
| *Tailscale not installed* (`not_installed`) | no `tailscale` binary found | step 1 |
| *Tailscale stopped* (`stopped`) | installed, not connected | step 2 |
| *Not published yet* (`not_published`) | connected, nothing points to Auris | step 3 (443, or 8443 / 10000 when taken) |
| *Ready* (`ready`) | a `tailscale serve` handler points to Auris | click the https address shown next to the badge, from any device of your tailnet |

The same information is available at `GET /api/remote-access`
([API](API.md)). On Windows Auris also looks for the CLI in
`C:\Program Files\Tailscale\`.

The **Security** block of the section also holds the *HTTPS terminated by a
proxy (Tailscale serve)* checkbox: it writes `system.behind_tls_proxy` (see the
reverse proxy section below). Leave it unticked with Tailscale Serve, which
already sends `X-Forwarded-Proto: https`.

### The name typed without https

A browser that is given `<name>.ts.net` alone may try plain HTTP first. Auris
therefore also publishes port 80 of the Tailscale name, only to **redirect** to
the HTTPS address, same path and query (#940):

```bash
tailscale serve --bg --http=80 http://127.0.0.1:3000/__tailscale-https
```

- Auris runs this command itself after **Publish over HTTPS**, and when it
  starts if it is already published: an existing installation has nothing to
  do. It needs Tailscale 1.52 or later; with an older one HTTPS works as
  before, without the redirect.
- The interface is never served over HTTP, the redirect only leads to the
  published address, and port 80 is open to your tailnet only. After a
  start, `http://` answers 404 until Auris has read that address from
  Tailscale; it keeps asking until Tailscale is connected, at least every 5
  minutes.
- Port 80 is left alone, with a line in the log, when another `tailscale serve`
  entry uses it or when another program of the machine listens on it (the web
  interface of a NAS for example): type `https://` in that case.

### Switch remote access off

`DELETE /api/remote-access/tailscale/serve` removes the HTTPS entry and the
redirect, and no entry that Auris did not create (the settings page has no
button for it yet):

```bash
curl -X DELETE -H "Authorization: Bearer <access token>" \
  http://127.0.0.1:3000/api/remote-access/tailscale/serve
```

By hand, with the HTTPS port in use:

```bash
tailscale serve --http=80 --set-path=/ off
tailscale serve --https=443 --set-path=/ off
```

If only the HTTPS entry is removed by hand, Auris removes the redirect at its
next start.

### Serve, not Funnel

`tailscale serve` is reachable from **your tailnet only**. `tailscale funnel`
would publish Auris on the **public Internet**; Auris refuses it: any request
that arrives through Funnel (it carries the `Tailscale-Funnel-Request` header)
gets a `404` on every route. Do not run `tailscale funnel` for Auris.

Tailscale Serve adds `X-Forwarded-Proto: https`, so the login cookie
(`auris_session`) is marked `Secure` automatically.

## 2. SSH tunnel

If you have SSH access to the machine, forward the Auris port to your device
and open `http://127.0.0.1:3000` there:

```bash
ssh -N -L 3000:127.0.0.1:3000 user@your-machine
```

Nothing to install on the Auris side, nothing exposed: the traffic travels
inside SSH. The page is plain HTTP on your own loopback, so the cookie is not
`Secure`; that is fine since it never leaves the tunnel.

## 3. Reverse proxy with HTTPS

With Caddy, nginx, Traefik… in front of Auris, terminate TLS in the proxy and
forward to Auris with the two headers Auris needs:

- `Host`: the public name, unchanged. Auris compares the `Origin` of browser
  requests with `Host` (or `X-Forwarded-Host`) and refuses a mismatch (403).
- `X-Forwarded-Proto: https`: makes the login cookie `Secure`.

For example with Caddy, which sets both by itself:

```caddyfile
auris.example.org {
    reverse_proxy 127.0.0.1:3000
}
```

With nginx:

```nginx
location / {
    proxy_pass http://127.0.0.1:3000;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;          # WebSocket
    proxy_set_header Connection "upgrade";
}
```

If your proxy cannot send `X-Forwarded-Proto`, turn on
`behind_tls_proxy` in `config.toml` instead:

```toml
[settings.system]
behind_tls_proxy = true
```

The cookie is then always `Secure`: **do not** set it if you still open Auris
over plain HTTP on your LAN, the browser would drop the cookie and you could not
log in.

Set an access token (see the warning above) before exposing the proxy.
