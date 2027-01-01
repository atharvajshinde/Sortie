{
  const all = (s) => document.querySelectorAll(s);
  const set = (s, text) => all(s).forEach((e) => { e.textContent = text; });

  for (const compare of all(".compare")) {
    const split = compare.querySelector("input");
    const move = () => compare.style.setProperty("--x", `${split.value}%`);
    split.addEventListener("input", move);
    move();
  }

  // The sheet: a jet and its paint change the drawing, the figures and the picture below.
  const sheet = document.getElementById("jets");
  const paints = sheet.querySelector(".paints");
  const flying = document.getElementById("flying");
  const worn = {};
  const paint = (label, id) => {
    worn[label.dataset.jet] = id;
    label.querySelector("img").src = `media/plan/${label.dataset.jet}_${id}.webp`;
  };
  const choose = (label) => {
    const { jet, name } = label.dataset;
    for (const cell of sheet.querySelectorAll("[data-f]")) cell.textContent = label.dataset[cell.dataset.f];
    paints.querySelectorAll("label").forEach((l) => l.remove());
    for (const entry of label.dataset.paints.split("|")) {
      const [id, title] = entry.split(":");
      const option = document.createElement("label");
      const input = document.createElement("input");
      const text = document.createElement("span");
      input.type = "radio";
      input.name = "paint";
      input.checked = id === (worn[jet] ?? "standard");
      input.addEventListener("change", () => paint(label, id));
      text.textContent = title;
      option.append(input, text);
      paints.append(option);
    }
    paints.hidden = false;
    // The fictional jet has one size of picture.
    flying.srcset = jet === "xf15" ? "" : `media/${jet}-1600.webp 1600w, media/${jet}.webp 3840w`;
    flying.src = jet === "xf15" ? "media/xf15_standard.webp" : `media/${jet}.webp`;
    flying.alt = `${name} in flight, drawn by the game`;
  };
  for (const label of sheet.querySelectorAll("[data-jet]")) {
    const input = label.querySelector("input");
    input.addEventListener("change", () => choose(label));
    if (input.checked) choose(label);
  }

  // A smaller number says less than none.
  const COUNT_FROM = 100;
  const COUNT_AGAIN_MS = 5 * 60 * 1000;

  // Rolls the drums of the download counter to `count`.
  const roll = (count) => {
    const line = document.querySelector("[data-count]");
    const drum = line.querySelector(".drum");
    const digits = String(count).padStart(4, "0");
    while (drum.children.length < digits.length) {
      const cell = document.createElement("i");
      const strip = document.createElement("span");
      strip.style.setProperty("--n", 0);
      strip.append(...[..."0123456789"].flatMap((d) => [d, document.createElement("br")]));
      cell.append(strip);
      drum.prepend(cell);
    }
    drum.setAttribute("aria-label", count.toLocaleString("en"));
    line.hidden = false;
    // The strips move only once the browser has shown them at zero.
    drum.getBoundingClientRect();
    const idle = digits.length - String(count).length;
    [...drum.children].forEach((cell, k) => {
      cell.classList.toggle("idle", k < idle);
      cell.firstChild.style.setProperty("--n", digits[k]);
    });
  };

  // The page names a release that works. This moves it on to the latest one.
  const update = async () => {
    const answer = await fetch("https://api.github.com/repos/atharvajshinde/Sortie/releases?per_page=100");
    if (!answer.ok) return;
    const releases = await answer.json();
    // Setup programs and whole packages; not the terrain packs, nor the parts that setups and updates fetch.
    const whole = /(-setup(\.exe)?|\.zip|\.AppImage|\.flatpak|\.deb|\.tar\.zst|\.apk)$/;
    const count = releases.flatMap((r) => r.assets).filter((a) => whole.test(a.name)).reduce((sum, a) => sum + a.download_count, 0);
    if (count >= COUNT_FROM) {
      roll(count);
    }
    const latest = releases.find((r) => !r.draft && !r.prerelease && r.tag_name.startsWith("v"));
    if (!latest) return;
    const { tag_name: tag, assets } = latest;
    const setup = assets.find((a) => a.name.endsWith("-windows-x86_64-setup.exe"));
    if (setup?.digest?.startsWith("sha256:")) {
      all("[data-setup]").forEach((a) => { a.href = setup.browser_download_url; });
      set("[data-version]", tag.replace(/^v/, ""));
      set("[data-size]", `${Math.round(setup.size / 1e6)} MB`);
      set("[data-hash]", setup.digest.slice(7));
    }
    const linux = assets.filter((a) => /(\.(AppImage|flatpak|deb|tar\.zst)|-linux-.*-setup)$/.test(a.name));
    if (linux.length) {
      const list = document.createElement("ul");
      list.className = "files";
      for (const file of linux) {
        const row = document.createElement("a");
        const size = document.createElement("span");
        row.href = file.browser_download_url;
        size.textContent = `${Math.round(file.size / 1e6)} MB`;
        row.append(file.name, size);
        const item = document.createElement("li");
        item.append(row);
        list.append(item);
      }
      const or = document.createElement("p");
      or.textContent = "Or build it yourself with Rust, a C compiler and CMake:";
      document.querySelector("[data-linux]").replaceChildren(list, or);
    }
  };
  update().catch(() => {});
  setInterval(() => {
    if (!document.hidden) update().catch(() => {});
  }, COUNT_AGAIN_MS);
}
