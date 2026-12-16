# Problem reports

The app can assemble a problem report: its version, the operating system, how
the last run ended and the end of its log. A person can copy it, save it, or,
in a build that has a report address, press **Send** (#50).

## What Send does

- It posts the text **exactly as shown on screen**, with the app's version and
  the operating system, and nothing else.
- Identifiers are withheld by default, before the text is shown: every VIN the
  app has recorded and anything else shaped like a VIN with a valid check digit
  is reduced to its manufacturer and model year, and the user name and home
  folder are taken out of file paths. The screen says what was taken out, and
  the person can turn it off.
- It is never automatic. There is no setting that sends reports for you.
- If the address cannot be reached, the report can still be copied or saved,
  exactly as before.

## Sharing what a vehicle taught

The same Send carries a **contribution** (#51): what was measured on the
connected vehicle, ruled out first, then established, then observed (which is
how a module map is made). It names the vehicle by make, model and model year;
the VIN is never included, and the text goes through the same withholding.
`GET /api/v1/vehicles/contribution` assembles it and sends nothing.

## Giving a build an address

The address is compiled in when the project builds a release:

```sh
AIM_REPORT_ENDPOINT=https://reports.example.org cargo build --release -p aim-api
```

It can be overridden when the app starts, by the same variable, which is how a
self-hosted endpoint or a test points the app elsewhere. Only `https://`
addresses are accepted, apart from `http://127.0.0.1` and `http://localhost`.
A build with no address shows no Send button. The address may include a path
(`https://example.org/wtfault`); reports go to `/v1/reports` below it.

The release workflow takes the address from the repository variable
`AIM_REPORT_ENDPOINT` (Settings, Secrets and variables, Actions, Variables)
and compiles it into both the Windows and the Android build. Left unset,
releases ship without Send. A value that is not `https://` stops the release
rather than shipping a build that would quietly drop it.

## Running the endpoint

`apps/report-endpoint` is the receiving end. It needs no database:

```sh
cargo run --release -p aim-report-endpoint -- --dir /var/lib/wtfault-reports --port 8790
```

Put it behind a proxy that terminates TLS, and pass `--trust-forwarded-for`
only then. Behind Cloudflare Tunnel, pass `--client-ip-header CF-Connecting-IP`
instead: every request arrives from the tunnel's connector, so without it all
senders would share one rate limit. What it promises:

| | |
|---|---|
| Body | At most 256 KiB of report text. Larger is refused before it is parsed. |
| Rate | 5 reports per address per hour, and 1,000 per day across everybody (`--per-address`, `--per-day`). |
| Storage | One text file per report under a folder per day: the text, version, platform and time of arrival. The sender's address is held in memory for the rate limit only. |
| Input | Only `version`, `platform` and `text` are accepted; anything else is refused. Nothing received is executed, fetched or used as a path. |

`GET /v1/health` answers `ok`. Reports arrive at `POST /v1/reports`.

### In a container

`apps/report-endpoint/Dockerfile` builds a small image (distroless, runs as an
unprivileged user, about 45 MB) from the repository root. Reports go to
`/data`, so mount a volume there:

```sh
docker build -f apps/report-endpoint/Dockerfile -t wtfault-report-endpoint .
docker run -d -p 127.0.0.1:8790:8790 -v wtfault-reports:/data --read-only wtfault-report-endpoint
```

`apps/report-endpoint/compose.yml` does the same with Compose, with the
container read-only and its capabilities dropped. As committed it answers on
`127.0.0.1:8790` only, which is the way to try Send without hosting anything:

```powershell
docker compose -f apps/report-endpoint/compose.yml up --build
$env:AIM_REPORT_ENDPOINT = "http://127.0.0.1:8790"   # then start the app or scripts\dev-core.ps1
```

Without Docker, `cargo run -p aim-report-endpoint -- --dir $env:TEMP\reports`
is the same endpoint on the same port.

### Serving it publicly from a home server

Two override files go on top of `compose.yml`. Either way the endpoint keeps
no host port of its own, and the release is pointed at the public name by
setting the `AIM_REPORT_ENDPOINT` repository variable to `https://` and that
name.

**Cloudflare Tunnel** (`compose.tunnel.yml`). Nothing is opened on the router
or the host firewall: a `cloudflared` container dials out and carries
requests back. It needs a Cloudflare account, a domain on Cloudflare, and a
tunnel created in the dashboard with a public hostname whose service is
`http://report-endpoint:8790`. The tunnel's token stays on the server:

```sh
echo "TUNNEL_TOKEN=..." > apps/report-endpoint/.env   # not committed
docker compose -f apps/report-endpoint/compose.yml -f apps/report-endpoint/compose.tunnel.yml up -d --build
```

**An existing Traefik** (`compose.traefik.yml`). Traefik terminates HTTPS. It
needs a DNS name pointing at the server, port 443 forwarded to Traefik and
allowed by the host firewall, and a Let's Encrypt certificate resolver
configured in Traefik. The endpoint trusts the X-Forwarded-For that Traefik
adds, so it goes on a network that only Traefik shares rather than on
Traefik's main network, where any other container could reach it and make up
an address. Create that network once and attach Traefik to it (also list it
as an external network in Traefik's own compose file, so it stays attached
when Traefik is recreated):

```sh
docker network create --internal wtfault-reports
docker network connect wtfault-reports traefik
REPORTS_HOST=reports.example.org docker compose -f apps/report-endpoint/compose.yml -f apps/report-endpoint/compose.traefik.yml up -d --build
```

`REPORTS_NETWORK` (default `wtfault-reports`), `TRAEFIK_ENTRYPOINT`
(`websecure`) and `TRAEFIK_CERTRESOLVER` (`letsencrypt`) match it to the
Traefik already running.

After either, `https://<name>/v1/health` should answer `ok` from outside the
home network. Reports are files in the `reports` volume; back it up like any
other.

**Going back to local only.** Starting `compose.yml` alone does not stop the
`tunnel` container: Compose leaves it running as an orphan on the same network,
so the public name keeps reaching the endpoint, now with every sender sharing
one rate limit because the local command ignores `CF-Connecting-IP`. Take the
public setup down with the files it was started with, or let the local start
remove it:

```sh
docker compose -f apps/report-endpoint/compose.yml -f apps/report-endpoint/compose.tunnel.yml down
# or
docker compose -f apps/report-endpoint/compose.yml up -d --build --remove-orphans
```

The second needs no `TUNNEL_TOKEN`. Then check that `https://<name>/v1/health`
no longer answers `ok` from outside. For Traefik, `down` with the Traefik files
does the same; a local start alone already drops the Traefik labels.
