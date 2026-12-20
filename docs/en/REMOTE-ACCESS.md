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

Auris **reads** the state of Tailscale and tells you what is missing, with the
exact commands for your machine. It never runs `tailscale` with a write
command: you run them yourself.

### Once, in the Tailscale admin console

In the [admin console](https://login.tailscale.com/admin/dns), turn on
**MagicDNS** and **HTTPS Certificates** (DNS page). Without them `tailscale
serve` cannot give you an HTTPS address.

### On the machine that runs Auris

1. **Install Tailscale**: <https://tailscale.com/download>
2. **Connect the machine to your tailnet**:

    ```bash
    tailscale up
    ```

3. **Publish Auris** (replace `3000` with the port Auris listens on):

    ```bash
    tailscale serve --bg --https=443 http://127.0.0.1:3000
    ```

    If port 443 already serves something else on this machine, use `8443`
    (then `10000`): the address then ends with `:8443`.

Open **Settings → Remote access**. Auris shows a status badge, the three steps
as a numbered list, and a **Copy** button next to each command, port included.
A step is ticked once it is done on this machine. No button runs a command: you
paste them in a terminal yourself. **Refresh** reads the state again after you
ran a command.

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
