// Takes a report from the website's form and writes it into the database.
// It keeps what the reader typed and the time, and nothing about the reader.
const FIELDS = ["kind", "system", "processor", "age", "memory", "graphics", "quality", "resolution", "fps", "jet"];
const SHORT = 100;
const LONG = 3000;
const LARGEST_BODY = 20_000;

export default {
  async fetch(request, env) {
    const origin = request.headers.get("Origin") ?? "";
    const allowed = env.ORIGIN.split(" ").includes(origin);
    const headers = allowed
      ? { "Access-Control-Allow-Origin": origin, "Access-Control-Allow-Headers": "Content-Type", Vary: "Origin" }
      : {};
    const answer = (status, message) => Response.json({ message }, { status, headers });

    if (new URL(request.url).pathname !== "/report") return answer(404, "Nothing here.");
    if (!allowed) return answer(403, "Reports come from the Sortie website.");
    if (request.method === "OPTIONS") return new Response(null, { status: 204, headers });
    if (request.method !== "POST") return answer(405, "Only reports are taken here.");

    // Used for counting within a minute, never stored.
    const { success } = await env.LIMIT.limit({ key: request.headers.get("CF-Connecting-IP") ?? "" });
    if (!success) return answer(429, "That was a lot of reports. Try again in a minute.");

    const body = await request.text();
    if (body.length > LARGEST_BODY) return answer(413, "The report is too long.");
    let report;
    try {
      report = JSON.parse(body);
    } catch {
      return answer(400, "The report could not be read.");
    }
    // People cannot see this field; programs that fill in forms do not know that.
    if (report?.website) return answer(200, "Thank you.");

    const clean = (value, longest) => (typeof value === "string" ? value.trim().slice(0, longest) : "");
    const values = FIELDS.map((name) => clean(report?.[name], SHORT));
    const text = clean(report?.text, LONG);
    if (!values[0]) return answer(400, "Choose what the report is about.");

    const columns = [...FIELDS, "text"];
    await env.DB.prepare(`INSERT INTO reports (${columns.join(", ")}) VALUES (${columns.map(() => "?").join(", ")})`)
      .bind(...values, text)
      .run();
    return answer(201, "Thank you.");
  },
};
