{
  const all = (s) => document.querySelectorAll(s);
  const set = (s, text) => all(s).forEach((e) => { e.textContent = text; });

  const split = document.getElementById("split");
  const move = () => document.getElementById("compare").style.setProperty("--x", `${split.value}%`);
  split.addEventListener("input", move);
  move();

  for (const button of all(".code button")) {
    button.addEventListener("click", async () => {
      const code = button.parentElement.querySelector("code");
      try {
        await navigator.clipboard.writeText(code.textContent);
        button.textContent = "Copied";
        setTimeout(() => { button.textContent = "Copy"; }, 2000);
      } catch {
        // Without clipboard access, select the text so that Ctrl+C copies it.
        getSelection().selectAllChildren(code);
      }
    });
  }

  // The page names a release that works. This moves it on to the latest one.
  const update = async () => {
    const answer = await fetch("https://api.github.com/repos/atharvajshinde/Sortie/releases/latest");
    if (!answer.ok) return;
    const { tag_name: tag, assets } = await answer.json();
    const setup = assets.find((a) => a.name.endsWith("-windows-x86_64-setup.exe"));
    if (setup?.digest?.startsWith("sha256:")) {
      all("[data-setup]").forEach((a) => { a.href = setup.browser_download_url; });
      set("[data-version]", tag.replace(/^v/, ""));
      set("[data-size]", `${Math.round(setup.size / 1e6)} MB`);
      set("[data-hash]", setup.digest.slice(7));
    }
    const linux = assets.filter((a) => /\.(AppImage|flatpak|deb|tar\.zst)$/.test(a.name));
    if (linux.length) {
      const list = document.createElement("ul");
      list.className = "links";
      for (const file of linux) {
        const row = document.createElement("a");
        const size = document.createElement("span");
        row.href = file.browser_download_url;
        size.className = "dim";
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
}
