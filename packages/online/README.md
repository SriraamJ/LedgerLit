# LedgerLit online demo

The mobile web app and the separate Windows demo use the same PostgreSQL books through the same API. The list reloads after sign-in, every four seconds while open, when the window regains focus, and after posting. Use synthetic data for this demo.

The shared access code gives access to a single demo company. It is generated on the VPS and entered in each client. The demo supports domestic taxable sales with the seeded catalogue, whole or fractional quantities, quotations, conversion to an invoice, and direct invoices. Saving a quotation leaves stock and accounts as they were. Posting an invoice validates current stock and writes its number, stock issues, and journal entries in one transaction. Each saved document is marked DEMO. Production account permissions, company migration, purchases, and payment recording are separate work.

## Deploy to a VPS

1. In a VPS shell, confirm that `docker compose version` works. Use the [Docker Compose installation guide](https://docs.docker.com/compose/install/linux/) if the plugin is missing.
2. Clone the LedgerLit repository and check out the online demo branch.

   ```sh
   git clone --branch online-demo https://github.com/SriraamJ/LedgerLit.git ledgerlit-demo
   cd ledgerlit-demo
   ```

3. Point `ledgerlit.shihaabtech.in` to your VPS. In the repository root, create a private `.env.online-demo` file.

   ```sh
   if [ ! -e .env.online-demo ]; then
     umask 077
     {
       printf 'LEDGERLIT_DEMO_PUBLIC_ORIGIN=https://ledgerlit.shihaabtech.in\n'
       printf 'LEDGERLIT_DEMO_DB_PASSWORD=%s\n' "$(openssl rand -hex 32)"
       printf 'LEDGERLIT_DEMO_TOKEN=%s\n' "$(openssl rand -hex 32)"
     } > .env.online-demo
   fi
   ```

   If the file already exists, edit only `LEDGERLIT_DEMO_PUBLIC_ORIGIN` to use `https://ledgerlit.shihaabtech.in`. The token is the demo access code. Read it on your VPS and share it privately with your testers. Keep the environment file in the application folder outside the public file directory.

4. Start the server and its dedicated PostgreSQL database.

   ```sh
   docker compose --env-file .env.online-demo -f packages/online/compose.yaml up -d --build
   curl --fail http://127.0.0.1:1421/health
   ```

   The health response should report `ready`. Compose gives PostgreSQL its own persistent volume. [PostgreSQL container documentation](https://hub.docker.com/_/postgres)

5. Add the demo subdomain and its Let's Encrypt certificate under **Domains → Add Domain** in [Webuzo](https://webuzo.com/docs/endusers-website-owners/add-domain/). Configure just that subdomain as an HTTPS reverse proxy to `http://127.0.0.1:1421`. The app binds to the VPS loopback interface and PostgreSQL stays on the Compose network.

   If Webuzo uses Apache for the domain, put the following in its [per-domain Apache configuration](https://webuzo.com/docs/developers/custom-virtualhost-config/) at `/var/webuzo-data/apache2/custom/domains/YOUR-DEMO-SUBDOMAIN.conf`. Validate the web server configuration before reloading it.

   ```apache
   ProxyPreserveHost On
   ProxyPass /.well-known/acme-challenge/ !
   ProxyPass / http://127.0.0.1:1421/
   ProxyPassReverse / http://127.0.0.1:1421/
   ```

   Open the HTTPS subdomain on your phone and enter the demo access code.

## Build the Windows demo for that VPS

On the Windows development computer, use the same dashboard origin as in `.env.online-demo`.

```powershell
npm ci
.\scripts\build-online-demo.ps1 -Origin https://ledgerlit.shihaabtech.in
```

Open `output/LedgerLit-Online-Demo/LedgerLit-Online-Demo.exe` and enter the same code. Create a quotation on the phone and watch it appear in Windows. Convert it to an invoice once, then verify both clients show the same invoice and stock balance.

## Private owner workspace rehearsal

The private owner service uses a separate staged SQLite company and the same Rust posting engine as LedgerLit. Its sign-in uses the staged company's owner password (12–256 bytes). Only the owner can sign in. The shared demo access code and PostgreSQL demo database have no access to this service.

Build `rehearse_online_migration` and `online_owner_engine` with Cargo using `--no-default-features --locked`. Run the migration example with a sample `.ledgerlit-backup` and a new database path in a private directory. It verifies the copy before publishing that file and fails if the destination already exists. Build the web client with `VITE_LEDGERLIT_OWNER_WEB=1`. Run `node packages/online/owner-server.mjs` with `LEDGERLIT_OWNER_ENGINE`, `LEDGERLIT_OWNER_DATABASE`, `LEDGERLIT_OWNER_FRONTEND` and `LEDGERLIT_OWNER_ORIGIN` pointing at the built engine, staged database, built web client and `http://127.0.0.1:1424`. The service listens on loopback.

Build the main Windows test app with `VITE_LEDGERLIT_OWNER_WORKSPACE_URL` set to the same loopback origin. Use a disposable Tauri identifier, a content security policy that allows that origin, and a copy of the pre-migration books in the test profile. The test in `owner.clients.mjs` uses a local WebView debugging endpoint on port `4204`, the original synthetic database path in `LEDGERLIT_TEST_ORIGINAL_BOOKS`, and the fixture owner password in `LEDGERLIT_TEST_LOCAL_PASSWORD`. Run this only with disposable sample books.

This is a release rehearsal for existing customers and products, quotations, and credit sales. Invoice series and stock location come from the restored company. Verify production onboarding, HTTPS deployment and the cutover of desktop writes before using a client company online. The online and pre-migration copies must never both accept live billing.

## VPS rehearsal with sample books

On the existing Webuzo host, pull the `online-demo` branch and run `bash packages/online/install-owner-pilot.sh` in the checkout from the root terminal. The pilot has its own Compose project and volume. The installer verifies the synthetic migration, adds the `/owner-pilot/` route ahead of the existing demo proxy, tests Apache before reloading, and checks the public HTTPS path. No customer data is accepted by the pilot seeder.

```bash
docker compose -f packages/online/owner-pilot.compose.yaml exec -T owner-pilot cat /pilot/owner-password
```

Use the generated password privately on the phone at `https://ledgerlit.shihaabtech.in/owner-pilot/` and inside the Windows rehearsal build. The Windows build uses `VITE_LEDGERLIT_OWNER_WORKSPACE_URL=https://ledgerlit.shihaabtech.in/owner-pilot` and a separate local sample profile. Use the same password for both online sessions.

Start with **Demo - Counter Customer**, **Demo - Hex Bolt Kit**, quantity **1**. On the phone save a quotation. On Windows open it, mark it sent and accepted, select **DEMO-S** and **Main**, then convert it to an invoice. Open **Sales invoices** on the phone and check for the same number. On a fresh pilot the first post is `DEMO-S/000008`.

```bash
docker compose -f packages/online/owner-pilot.compose.yaml exec -T owner-pilot \
  node packages/online/owner-pilot-check.mjs DEMO-S/000008
```

Use the actual synced invoice reference in the check. It compares all opening invoices, stock quantities and values by warehouse, receivables, and journal balances with the verified pilot baseline and reconciles each new invoice. The expected result is `"status":"matched"` with `"journalDifferencePaise":0`.
