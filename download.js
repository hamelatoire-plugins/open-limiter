// Checks the latest GitHub release and fixes up the download links.
//
// - No release yet (404): every download link goes to the releases page instead.
// - A release: links with data-asset-pattern (file names that carry the version,
//   like the Windows installer) get the real URL. Links to files the release
//   doesn't have are hidden, except data-fallback ones, which go to its page.
// - Anything else (offline, rate limited): the links are left as they are.
(async () => {
  const repo = "hamelatoire-plugins/open-limiter";
  const releases = `https://github.com/${repo}/releases`;
  const note = document.getElementById("release-note");
  const links = document.querySelectorAll("a[data-asset], a[data-asset-pattern]");

  let response;
  try {
    response = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, {
      headers: { Accept: "application/vnd.github+json" },
    });
  } catch {
    return;
  }

  if (response.status === 404) {
    for (const link of links) link.href = releases;
    note.classList.add("warn");
    note.innerHTML =
      `There's no release yet, so these links go to the ` +
      `<a href="${releases}">releases page</a>. Until the first one, ` +
      `<a href="https://github.com/${repo}#building">build it from source</a>.`;
    return;
  }
  if (!response.ok) return;

  const release = await response.json();
  const assets = release.assets || [];

  for (const link of links) {
    let asset;
    if (link.dataset.asset) {
      asset = assets.find((a) => a.name === link.dataset.asset);
    } else {
      const pattern = new RegExp(link.dataset.assetPattern);
      asset = assets.find((a) => pattern.test(a.name));
    }
    if (asset) {
      link.href = asset.browser_download_url;
    } else if (link.hasAttribute("data-fallback")) {
      link.href = release.html_url || `${releases}/latest`;
    } else {
      link.closest("li").hidden = true;
    }
  }

  // The ARM64 Linux card (open-plugins-bundle ADR 0012) stays hidden until the latest release
  // has one of its files. Then the four platform cards sit two by two.
  const arm64 = document.getElementById("linux-arm64");
  if (arm64 && [...arm64.querySelectorAll("li")].some((li) => !li.hidden)) {
    arm64.hidden = false;
    arm64.closest(".grid").classList.add("two");
  }

  const name = release.name || release.tag_name;
  note.textContent = `Latest: ${name}. Older versions are on the `;
  const all = document.createElement("a");
  all.href = releases;
  all.textContent = "releases page";
  note.append(all, ".");
})();
