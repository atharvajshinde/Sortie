{
  // The address that `wrangler deploy` prints, see feedback/README.md.
  const ONLINE = "https://sortie-feedback.sortie-rust.workers.dev";
  const here = location.hostname === "127.0.0.1";
  const server = here ? "http://127.0.0.1:8787" : ONLINE;

  const form = document.getElementById("report");
  const button = form.querySelector("button[type=submit]");
  const status = form.querySelector("[role=status]");
  const choose = (name, value) => {
    const field = form.elements[name];
    if ([...field.options].some((o) => o.value === value)) field.value = value;
  };

  // What the browser tells every page, so that nobody has to look it up. The reader can change all of it.
  const system = async () => {
    const agent = navigator.userAgent;
    if (agent.includes("Android")) return "Android";
    if (agent.includes("Linux")) return "Linux";
    if (!agent.includes("Windows")) return "";
    const facts = await navigator.userAgentData?.getHighEntropyValues?.(["platformVersion"]).catch(() => null);
    // Windows 11 reports itself as 13 or higher.
    if (!facts?.platformVersion) return "";
    return parseInt(facts.platformVersion, 10) >= 13 ? "Windows 11" : "Windows 10";
  };
  const graphics = () => {
    const gl = document.createElement("canvas").getContext("webgl");
    const more = gl?.getExtension("WEBGL_debug_renderer_info");
    const name = gl ? String(gl.getParameter(more ? more.UNMASKED_RENDERER_WEBGL : gl.RENDERER)) : "";
    // Chrome: "ANGLE (maker, chip and driver, version)".
    const chip = /^ANGLE \([^,]*, (.*), [^,]*\)$/.exec(name)?.[1] ?? name;
    const short = chip.replace(/\((R|TM)\)/gi, "").replace(/^(ANGLE|Mesa)\s+/, "")
      .replace(/\s+(Direct3D|OpenGL|Vulkan|vs_).*$/, "").replace(/\s*\(0x[0-9a-f]+\)/i, "").replace(/\s+/g, " ").trim();
    return /swiftshader|llvmpipe|webkit|basic render/i.test(short) ? "" : short.slice(0, 100);
  };
  system().then((name) => choose("system", name));
  form.elements.graphics.value = graphics();
  const pixels = [screen.width, screen.height].map((n) => Math.round(n * devicePixelRatio));
  choose("resolution", `${Math.max(...pixels)}x${Math.min(...pixels)}`);

  if (!server) {
    button.disabled = true;
    status.textContent = "The form opens with version 1.0.";
  }
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    button.disabled = true;
    status.textContent = "Sending.";
    let sent = false;
    let message = "It did not arrive. Your text is still here: please try again.";
    try {
      const answer = await fetch(`${server}/report`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(Object.fromEntries(new FormData(form))),
      });
      sent = answer.ok;
      if (!sent) message = (await answer.json()).message;
    } catch {
      // No connection, or an answer that is no report: the message above says enough.
    }
    button.disabled = false;
    if (sent) form.elements.text.value = "";
    status.textContent = sent ? "Thank you, it has arrived." : message;
  });
}
