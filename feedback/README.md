# Feedback database

The form on the website sends each report to `worker.js`, which writes one row into a Cloudflare D1 database. No names, e-mail or network addresses are stored.

| Task | Command, in this folder |
|---|---|
| Try it on this PC | `npx wrangler d1 execute sortie-feedback --local --file schema.sql`, then `npx wrangler dev --var ORIGIN:http://127.0.0.1:8765` |
| Put it online, once | `npx wrangler login`, `npx wrangler d1 create sortie-feedback`, copy the id into `wrangler.toml`, `npx wrangler d1 execute sortie-feedback --remote --file schema.sql`, `npx wrangler deploy`, and put the address it prints into `website/feedback.js` |
| Read the last reports | `npx wrangler d1 execute sortie-feedback --remote --command "SELECT * FROM reports ORDER BY id DESC LIMIT 20"` |
| Speed by graphics chip | `npx wrangler d1 execute sortie-feedback --remote --command "SELECT graphics, quality, fps, count(*) AS reports FROM reports GROUP BY 1, 2, 3 ORDER BY 4 DESC"` |
