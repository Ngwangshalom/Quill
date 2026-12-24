# Putting It Online

Your service runs on your computer. Now people need to reach it. This chapter takes a Quill service from your desktop to the internet in one of three ways:

- **A hosting service**, like Render, Railway or Fly.io. You push your code and it does the rest. The easiest start.
- **Your own server** (a VPS) with Linux. More steps, more control, and often cheaper as you grow.
- **Docker** on your own server, which packs the service and everything it needs into one image.

The service in this chapter is the one from [Building a Web Service](web.md), with a database from [Saving Data in a Database](database.md):

```quill,ignore,file=server.quill
bring web
bring db
permit read "data"
permit write "data"
permit env "SHOP_TOKEN"
allow origin "https://shop.example.com"

made = change("data/shop.db", "create table if not exists orders (id integer primary key, item text)")
  on DatabaseFailed -> say "The database can't be opened."

route GET "/health"
  respond 200, "ok"
```

## Before you deploy

Check these on your computer first. Each one is a problem that is much harder to find on a server:

1. **`quill check server.quill` finds no problems, and `quill test .` passes.**
2. **The service has a `/health` route** that answers `200`. Hosting services and monitors call it to see that the service is alive.
3. **Secrets come from settings, not from the code.** A key or a token is read with `env("SHOP_TOKEN")` and a `permit env`, never written in a `.quill` file, which ends up in git.
4. **Data lives in one folder**, like `data/`. That folder is the one thing a server must keep between restarts. Add it to `.gitignore`, so your test data stays off the server.
5. **`allow origin` names your real website**, if a browser calls the service from one.

Quill serves on the port in the `PORT` setting, 8080 when it isn't set. Hosting services set `PORT` for you.

## On a hosting service, with Docker

Hosting services build a **Dockerfile**: a recipe that installs Quill and starts your service. Put this one next to `server.quill`:

```text
FROM rust:1-slim AS build
RUN cargo install --git https://github.com/Ngwangshalom/Quill --branch main --locked

FROM debian:bookworm-slim
COPY --from=build /usr/local/cargo/bin/quill /usr/local/bin/quill
WORKDIR /app
COPY . .
ENV QUILL_NO_EDITOR_SETUP=1
CMD ["quill", "run", "server.quill"]
```

The first part builds Quill from its source code. The second copies only the finished `quill` program and your files into a small Linux image, then runs your service. Quill carries its own SQLite, time zones and web certificates, so the image needs nothing else.

On **Render**, for example:

1. Push your project to GitHub.
2. Choose **New → Web Service**, pick the repository, and choose **Docker** as the runtime.
3. Set **Health Check Path** to `/health`.
4. Under **Environment**, add each secret your permits name, like `SHOP_TOKEN`.
5. Deploy. Render sets `PORT`, builds the image, and gives you an address with HTTPS.

Railway and Fly.io read the same Dockerfile.

**Your data needs a disk.** On a hosting service, files a service writes are lost when it restarts or deploys, unless you attach a persistent disk. On Render, add a **Disk** and mount it at `/app/data`, the `data` folder next to `server.quill` inside the image. Without one, every deploy starts with an empty database.

## On your own server

A VPS is a Linux computer in a data center that you rent by the month. These steps are for Ubuntu or Debian; run them as a user that can use `sudo`.

### 1. Install Quill and your service

Make a user for the service, so it can touch only its own files, then install Quill as that user and fetch your code:

```text
sudo adduser --disabled-password --gecos "" shop
sudo -iu shop
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/Ngwangshalom/Quill/releases/latest/download/quill-installer.sh | sh
git clone https://github.com/you/shop.git
cd shop
~/.quill/bin/quill check server.quill
exit
```

### 2. Keep the secrets in a settings file

Write the secrets in a file only root can read:

```text
sudo nano /etc/shop.env
```

```text
SHOP_TOKEN=a-long-random-secret
PORT=8080
QUILL_WORKERS=200
QUILL_ROUTE_SECONDS=30
```

`QUILL_WORKERS` and `QUILL_ROUTE_SECONDS` are optional. Without them, Quill starts eight workers for each core, from 32 to 256, and stops a route that works for more than 30 seconds (see [Workers](web.md#workers)).

```text
sudo chmod 600 /etc/shop.env
```

### 3. Keep it running with systemd

systemd starts your service when the server boots and starts it again if it stops. Write `/etc/systemd/system/shop.service`:

```text
[Unit]
Description=Shop service, written in Quill
After=network.target

[Service]
User=shop
WorkingDirectory=/home/shop/shop
EnvironmentFile=/etc/shop.env
Environment=QUILL_NO_EDITOR_SETUP=1
ExecStart=/home/shop/.quill/bin/quill run server.quill
Restart=on-failure
LimitNOFILE=65536

[Install]
WantedBy=multi-user.target
```

Every open connection counts as an open file, and Linux often allows a program only 1,024 of them. `LimitNOFILE=65536` allows more, so many visitors at once don't use them up.

Then start it, and have it start after every reboot:

```text
sudo systemctl daemon-reload
sudo systemctl enable --now shop
sudo systemctl status shop
```

Quill prints one line for each request, like `POST /orders 201 12ms`. Read them with `journalctl -u shop -f`.

### 4. HTTPS with Caddy

People should reach your service at `https://api.example.com`, not at a port. **Caddy** is a web server that gets an HTTPS certificate for you and passes each request on to Quill. Install it (see caddyserver.com for the commands for your system), point your domain's DNS at the server, and write `/etc/caddy/Caddyfile`:

```text
api.example.com {
    reverse_proxy localhost:8080
}
```

```text
sudo systemctl reload caddy
```

### 5. Close everything else

Quill listens on every network address, so close port 8080 to the outside and let people in only through Caddy:

```text
sudo ufw allow OpenSSH
sudo ufw allow 80
sudo ufw allow 443
sudo ufw enable
```

### 6. Updating

When you push a change, update the server like this:

```text
sudo -iu shop
cd shop
git pull
~/.quill/bin/quill check server.quill && ~/.quill/bin/quill test .
exit
sudo systemctl restart shop
```

The restart is gentle: Quill finishes the requests it is answering before it stops (see [Stopping the server](web.md#stopping-the-server)).

`quill check` and `quill test` run before the restart, so a mistake stops the update and the old version keeps serving. Your `data` folder isn't in git, so `git pull` leaves the database alone. Copy `data/shop.db` somewhere safe now and then: that file *is* your business.

Update Quill itself with `~/.quill/bin/quill update`, then restart the service.

## Docker on your own server

With Docker installed on the server, build the image from the Dockerfile above and run it:

```text
docker build -t shop .
docker run -d --name shop \
  --restart unless-stopped \
  --stop-timeout 35 \
  --ulimit nofile=65536:65536 \
  --env-file /etc/shop.env \
  -p 127.0.0.1:8080:8080 \
  -v shop-data:/app/data \
  shop
```

- `--restart unless-stopped` starts it again after a crash or a reboot, like systemd.
- `--stop-timeout 35` gives Quill time to finish the requests it is answering. Without it, Docker waits only 10 seconds.
- `--ulimit nofile=65536:65536` lets many visitors be connected at once.
- `--env-file` gives it the secrets.
- `-p 127.0.0.1:8080:8080` lets only this server reach it, so Caddy stays the way in.
- `-v shop-data:/app/data` keeps the `data` folder in a Docker volume, so the database outlives the container.

To update: `git pull`, `docker build -t shop .`, then `docker stop shop`, `docker rm shop` and the same `docker run` again.

## Common mistakes

- **Forgetting the disk.** The service works, then every deploy empties the database. Give `data` a persistent disk or a volume.
- **A secret in the code.** It is in git forever, even after you delete the line. Read it with `env(...)`, and change the secret.
- **A missing setting.** If `/etc/shop.env` or the hosting service doesn't set `SHOP_TOKEN`, `env("SHOP_TOKEN")` is `missing`. Handle it, so the service says what's wrong instead of failing on the first request.
- **Leaving port 8080 open.** Anyone could call the service without HTTPS. Close it with the firewall, or publish it only on `127.0.0.1`.
- **`QUILL_NOW` on a server.** It fixes the clock for tests. A server that has it set never sees a new day.
- **Restarting without checking.** Always run `quill check` and `quill test` before `systemctl restart`.

## Try it

1. Add a `/health` route to your service and call it with `curl http://localhost:8080/health`.
2. Write the Dockerfile above next to your service, and build it with `docker build -t shop .` on your computer. Run it with `docker run -p 8080:8080 shop`, and call `/health` again.
3. Run the image with `-v shop-data:/app/data`, save a row, stop the container, start a new one, and check that the row is still there.
4. Deploy the service to a hosting service of your choice, and call its `/health` from your phone.
