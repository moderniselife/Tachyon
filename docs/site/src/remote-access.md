# Remote access

By default Tachyon listens on your local network. To watch away from home you put it behind HTTPS, tell Tachyon its public address, and check it from a browser that is not on your network.

Open **Admin, Remote access**. It shows the addresses people on your network use, the public address, a reachability test and ready-made snippets for Caddy, nginx, Traefik and Tailscale.

## Choose a way in

| Way | Good for | Notes |
| --- | --- | --- |
| Tailscale | Family and your own devices | No open ports. `tailscale serve --bg 8790` gives an HTTPS address only your tailnet reaches; `tailscale funnel --bg 8790` opens it to the internet. |
| Caddy | A domain you own | Gets and renews the certificate on its own. Shortest config. |
| nginx or Traefik | You already run one | Snippets on the page. |

Do not expose port 8790 directly over plain HTTP: tokens would cross the internet unencrypted.

## Set the public address

Set `public_url = "https://tachyon.example.com"` in `tachyon.toml`, or type it on the Remote access page. It is used in invite links and shown to the people you invite. The value saved on the page wins over the file.

## Tell Tachyon about your proxy

A proxy hides each viewer's address behind its own. Tachyon believes the `X-Forwarded-For` header only when the connection comes from an address in `trusted_proxies` (default: this machine only). If the proxy runs elsewhere, for example another container, list its address or range:

```toml
trusted_proxies = ["127.0.0.0/8", "::1/128", "172.18.0.0/16"]
```

Tachyon reads the header from the right and skips trusted proxies, so a client cannot invent its own address. Without this the sign-in limit sees every viewer as one address and the LAN test below is wrong.

## Test it

Press **Test reachability** with the public address filled in. Tachyon issues a one-time code and your browser fetches `<public_url>/api/v1/health?nonce=...` itself, so the test follows the same road as a real visitor. The result says whether the browser got through and whether the request arrived at the server. For a real outside check, run it from a phone on mobile data. A browser on your own network may pass while the outside world cannot get in (NAT loopback), or the reverse.

Common results:

- Browser failed, nothing arrived: DNS, firewall or port forward.
- Browser failed, request arrived: the page's address is different from the server's (mixed content, CORS in a proxy that overrides headers).
- Both fine: you are done.

## Limit bandwidth away from home

`remote_max_bitrate_kbps` caps the bitrate for clients that are not on your local network. The server lowers the quality it offers to that bitrate. Local means loopback, private IPv4 (10/8, 172.16/12, 192.168/16), link-local and IPv6 ULA (fc00::/7). Tailscale addresses are not local, so the cap applies to them. 0 means no cap. Set it in the file or in **Settings**.

## Sign-in protection

Repeated wrong passwords lock that address and user name: five free tries, then 5 s, 10 s, 20 s and so on up to 15 minutes. Every address also has a cap across user names. A locked caller gets `429` with `Retry-After` even with the right password. The Jellyfin sign-in uses the same counters. Counters are in memory and reset when the server restarts.

## Snippets

Caddy:

```
tachyon.example.com {
    reverse_proxy 127.0.0.1:8790
}
```

Caddy sets `X-Forwarded-For` for you. Streaming needs no special timeouts. The page fills in your host name and port.
