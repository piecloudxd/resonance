# Resonance — Rust starter

A lightweight modpack manager starter built with Rust, Axum, Askama, HTMX, PostgreSQL and plain CSS.

## Included
- Server-rendered dashboard and modpack detail pages
- Create modpacks and add/remove project records
- Modrinth project search and project pages (description, gallery, versions, version details) with "add to modpack"
- CurseForge search endpoint placeholder (requires a key and is deliberately isolated)
- PostgreSQL schema and Docker Compose deployment
- Health endpoint at `/health`

This is a development starter, **not a production-ready public service**. It does not yet include user accounts, authorization, rate limiting, CSRF protection, password recovery, or complete CurseForge integration. Do not expose it publicly with private user data until those are implemented and reviewed.

## Run with Docker Compose / Dockhand

1. Copy `.env.example` to `.env`.
2. Set a strong `POSTGRES_PASSWORD` and make `DATABASE_URL` use the same password:
   `postgres://resonance:YOUR_PASSWORD@db:5432/resonance`
3. Optionally add `CURSEFORGE_API_KEY`.
4. Deploy the Compose project.
5. In Pangolin, route your hostname to the app service on port `3000`. The app is only exposed on the internal Compose network; PostgreSQL is not published.

## Run locally

Install Rust, run PostgreSQL, set `DATABASE_URL`, then:

```sh
cargo run
```

The app runs on `http://localhost:3000` by default. SQL migrations run automatically at startup.

## Notes
- Modrinth search uses its public API.
- CurseForge requires an API key. The starter returns a clear not-configured response until the integration is completed.
- Modpack records are currently shared; add authentication and ownership checks before a public launch.
- Webhook smoke-test marker: this README update is intended to test Dockhand's GitHub push webhook.

<!-- webhook-test: push event check 2026-12-17 -->
