const S = {
  settings: { vm_root: "", runtime: "", animations: true },
  onboarded: false,
  default_vm_root: "",
  runtimes: [],
  versions: [],
  vms: [],
  tabs: [],
  active: null,
  view: "home",
  settingsTab: "General",
  onboardStep: 0,
  draftRoot: "",
  draftRuntime: "",
  marketQuery: "",
  modal: null,
  install: null,
  installPoll: null,
  outputs: {},
};

const esc = (value) =>
  String(value ?? "").replace(/[&<>"']/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch]));

const icon = {
  close: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>',
  gear: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h10M18 7h2M4 17h2M10 17h10M8 5v4M16 15v4"/></svg>',
};

async function api(url, body) {
  const options = body === undefined ? {} : { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
  const response = await fetch(url, options);
  const data = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(data.error || response.statusText || "request failed");
  return data;
}

function toast(message, error = false) {
  const host = document.getElementById("toasts");
  const node = document.createElement("div");
  node.className = `toast${error ? " error" : ""}`;
  node.textContent = message;
  host.append(node);
  setTimeout(() => node.remove(), error ? 8000 : 4000);
}

function vmFor(path) {
  return S.vms.find((vm) => vm.config === path);
}

function activeVm() {
  return S.active ? vmFor(S.active) : null;
}

function statusClass(vm) {
  if (!vm) return "stopped";
  if (vm.running) return "running";
  if (vm.status === "starting" || vm.status === "stopping") return "busy";
  if (vm.status === "failed") return "failed";
  return "stopped";
}

function initial(name) {
  return (name || "?").trim().charAt(0).toUpperCase() || "?";
}

function output(path, key, value) {
  S.outputs[path] ||= {};
  if (value !== undefined) S.outputs[path][key] = value;
  return S.outputs[path][key] || "";
}

async function load() {
  const data = await api("/api/state");
  S.settings = data.settings || S.settings;
  S.onboarded = Boolean(data.onboarded);
  S.default_vm_root = data.default_vm_root || "";
  S.runtimes = data.runtimes || [];
  S.versions = data.versions || [];
  S.vms = data.vms || [];
  S.tabs = S.tabs.filter((path) => S.vms.some((vm) => vm.config === path));
  if (S.active && !S.tabs.includes(S.active)) S.active = S.tabs[0] || null;
  if (!S.onboarded) {
    S.view = "onboarding";
    if (!S.draftRoot) S.draftRoot = S.settings.vm_root || S.default_vm_root;
    if (!S.draftRuntime) S.draftRuntime = S.settings.runtime || S.runtimes[0] || "";
  } else if (S.view === "onboarding") {
    S.view = "home";
  }
  if (S.view === "vm" && !activeVm()) S.view = "home";
  render();
}

function render() {
  document.body.classList.toggle("onboarding", !S.onboarded);
  document.body.classList.toggle("no-animation", !S.settings.animations);
  renderChrome();
  renderView();
  renderModal();
}

function renderChrome() {
  const tabs = document.getElementById("tabs");
  tabs.innerHTML = S.tabs
    .map((path) => {
      const vm = vmFor(path);
      const active = S.view === "vm" && S.active === path;
      const cls = statusClass(vm);
      return `<button class="tab${active ? " active" : ""}" role="tab" aria-selected="${active}" data-action="open-tab" data-path="${esc(path)}" title="${esc(vm?.name || path)}">
        <span class="badge small">${esc(initial(vm?.name))}</span>
        <span class="tab-name">${esc(vm?.name || "VM")}</span>
        <span class="dot ${cls}"></span>
        <span class="tab-close" role="button" aria-label="Close tab" title="Close tab; the VM keeps running" data-action="close-tab" data-path="${esc(path)}">${icon.close}</span>
      </button>`;
    })
    .join("");
  const engine = document.getElementById("engine");
  const ready = Boolean(S.settings.runtime);
  engine.innerHTML = `<i style="background:${ready ? "#83b68a" : "#777"}"></i>${ready ? "Runtime ready" : "Runtime not set"}`;
}

function renderView() {
  const view = document.getElementById("view");
  if (!S.onboarded) {
    view.innerHTML = onboardingView();
    return;
  }
  if (S.view === "market") view.innerHTML = marketplaceView();
  else if (S.view === "settings") view.innerHTML = settingsView();
  else if (S.view === "vm" && activeVm()) view.innerHTML = vmView(activeVm());
  else view.innerHTML = homeView();
  if (S.view === "market") bindMarketSearch();
}

function homeView() {
  const rows = S.vms
    .map(
      (vm) => `<button class="landing-row" data-action="open-tab" data-path="${esc(vm.config)}" title="${esc(vm.directory)}">
        <span class="badge small">${esc(initial(vm.name))}</span>
        <span>${esc(vm.name)}</span>
        <small>${vm.running ? "running" : "stopped"}</small>
      </button>`,
    )
    .join("");
  return `<section class="empty-state">
    <div class="empty-mark" aria-hidden="true">macos-vm</div>
    <h1>Run macOS on Windows.</h1>
    <p>Keep every guest in its own folder, open it in a tab, or inject a project and run its tests over SSH.</p>
    <div class="actions">
      <button class="button primary" data-action="new-tab">New VM</button>
      <button class="button" data-action="open-market">Browse marketplace</button>
    </div>
    <div class="landing-list">
      ${rows || '<div class="landing-empty">No VMs installed yet.</div>'}
      <button class="landing-row landing-marketplace" data-action="open-market">Install a macOS version</button>
    </div>
  </section>`;
}

function onboardingView() {
  const step = S.onboardStep;
  if (step === 0) {
    return `<section class="onboarding">
      <div class="empty-mark" aria-hidden="true">macos-vm</div>
      <span class="step">1 / 3</span>
      <h1>A desktop workspace for macOS VMs</h1>
      <p>Each VM lives in one folder. Run it in a tab, keep snapshots of its settings, and run project tests inside the guest over SSH.</p>
      <div class="actions"><button class="button primary" data-action="wizard-next">Next</button></div>
    </section>`;
  }
  if (step === 1) {
    return `<section class="onboarding">
      <div class="empty-mark" aria-hidden="true">macos-vm</div>
      <span class="step">2 / 3</span>
      <h1>Where should the VMs live?</h1>
      <p>Every installed macOS version gets its own folder under this root. You can change it later in Settings.</p>
      <div class="fields"><label class="field full">VM folder
        <input id="wizard-root" value="${esc(S.draftRoot || S.default_vm_root)}" spellcheck="false" placeholder="D:\\VMs">
        <small>Absolute path. Existing VMs keep their current location.</small>
      </label></div>
      <div class="actions"><button class="button" data-action="wizard-back">Back</button><button class="button primary" data-action="wizard-next">Next</button></div>
    </section>`;
  }
  const detected = S.runtimes.length
    ? `<div class="detected">${S.runtimes.map((path) => `<button data-action="use-runtime" data-path="${esc(path)}" title="${esc(path)}">${esc(path)}</button>`).join("")}</div>`
    : `<p class="muted">No runtime found automatically. Point to the folder that contains qemu-system-x86_64.exe and reims-util.exe.</p>`;
  return `<section class="onboarding">
    <div class="empty-mark" aria-hidden="true">macos-vm</div>
    <span class="step">3 / 3</span>
    <h1>Point to the Weims runtime</h1>
    <p>The runtime supplies QEMU, the graphics device and reims-util. The app uses it in place; nothing is copied into the VM folder.</p>
    <div class="fields"><label class="field full">Runtime folder
      <input id="wizard-runtime" value="${esc(S.draftRuntime)}" spellcheck="false" placeholder="C:\\Users\\you\\AppData\\Local\\Weims\\Manager\\runtimes\\...">
    </label></div>
    ${detected}
    <div class="actions"><button class="button" data-action="wizard-back">Back</button><button class="button primary" data-action="wizard-finish">Finish</button></div>
  </section>`;
}

function vmView(vm) {
  const cls = statusClass(vm);
  const status = vm.running ? "running" : vm.status || "stopped";
  const test = output(vm.config, "test");
  const log = output(vm.config, "console");
  return `<div class="page">
    <header class="vm-head">
      <div>
        <span class="eyebrow">VIRTUAL MACHINE</span>
        <h1>${esc(vm.name)}</h1>
        <div class="path" title="${esc(vm.directory)}">${esc(vm.directory)}</div>
      </div>
      <div class="actions">
        <span class="status ${cls}"><i></i>${esc(status)}</span>
        ${vm.running ? `<button class="button" data-action="stop-vm" data-path="${esc(vm.config)}">Stop</button>` : `<button class="button primary" data-action="start-vm" data-path="${esc(vm.config)}">Start</button>`}
        <button class="button" data-action="vm-settings" data-path="${esc(vm.config)}">Settings</button>
      </div>
    </header>
    <div class="vm-grid">
      <section class="panel">
        <div class="panel-head"><h2>Machine</h2><span class="muted mono">${esc(vm.resolution)}</span></div>
        <dl class="kv">
          <dt>CPU</dt><dd>${vm.cpus} vCPU</dd>
          <dt>Memory</dt><dd>${Math.round(vm.memory_mib / 1024)} GiB</dd>
          <dt>SSH</dt><dd>127.0.0.1:${vm.ssh_port}</dd>
          <dt>Folder</dt><dd title="${esc(vm.directory)}">${esc(vm.directory)}</dd>
        </dl>
        <p class="muted">The guest window opens separately. Closing this tab leaves the VM running.</p>
      </section>
      <section class="panel">
        <div class="panel-head"><h2>Run tests in the guest</h2></div>
        <label class="field">Project folder
          <input id="test-project" value="${esc(output(vm.config, "project"))}" placeholder="D:\\work\\my-project" spellcheck="false">
        </label>
        <label class="field">Command
          <input id="test-command" value="${esc(output(vm.config, "command") || "npm test")}" spellcheck="false">
        </label>
        <div class="actions"><button class="button primary" data-action="run-test" data-path="${esc(vm.config)}">Inject and run</button></div>
        <pre class="output" id="test-output">${esc(test || "No run yet.")}</pre>
      </section>
      <section class="panel wide">
        <div class="panel-head"><h2>Console</h2><button class="button small" data-action="refresh-log" data-path="${esc(vm.config)}">Refresh</button></div>
        <pre class="output tall" id="console">${esc(log || "No log yet.")}</pre>
      </section>
    </div>
  </div>`;
}

function marketplaceView() {
  const missing = !S.settings.runtime;
  return `<div class="page">
    <button class="back-button" data-action="home">← back to homepage</button>
    <div class="market-head">
      <div><span class="eyebrow">MARKETPLACE</span><h1>Install macOS</h1><p>Online recovery installers. macOS downloads its latest release during setup.</p></div>
      <div class="market-tools">
        <input class="search" id="market-search" value="${esc(S.marketQuery)}" placeholder="Search versions..." aria-label="Search macOS versions">
      </div>
    </div>
    ${missing ? `<div class="notice warn">Set a runtime folder in Settings before installing. <button class="button small" data-action="open-settings">Open settings</button></div>` : ""}
    <div class="market-grid" id="market-grid">${marketCards()}</div>
  </div>`;
}

function marketCards() {
  const query = S.marketQuery.trim().toLowerCase();
  const versions = S.versions.filter((version) =>
    `${version.name} ${version.slug} ${version.number}`.toLowerCase().includes(query),
  );
  if (!versions.length) return `<div class="market-empty">No versions match your search.</div>`;
  return versions
    .map((version) => {
      const disabled = !S.settings.runtime;
      return `<article class="market-card">
        <div class="market-card-head">
          <span class="badge">${esc(initial(version.name))}</span>
          <div><h2>macOS ${esc(version.name)}</h2><code>${esc(version.slug)} · ${esc(version.number)}</code></div>
        </div>
        <p class="market-description">Online installer for Intel Macs${version.tested ? ", verified to the recovery menu." : "."}</p>
        <div class="market-meta">
          <span>64 GB+ disk</span>
          <span>SSH</span>
          ${version.tested ? '<span class="tested">tested</span>' : ""}
        </div>
        <div class="market-actions">
          <button class="button primary" data-action="install-version" data-slug="${esc(version.slug)}" ${disabled ? `disabled title="Set a runtime folder first"` : ""}>Install</button>
        </div>
      </article>`;
    })
    .join("");
}

function bindMarketSearch() {
  const search = document.getElementById("market-search");
  if (!search) return;
  search.addEventListener("input", (event) => {
    S.marketQuery = event.currentTarget.value;
    document.getElementById("market-grid").innerHTML = marketCards();
  });
}

function settingsView() {
  const tab = S.settingsTab;
  const tabs = ["General", "VM", "About"]
    .map((name) => `<button class="settings-tab${tab === name ? " active" : ""}" data-action="settings-tab" data-tab="${name}" role="tab" aria-selected="${tab === name}">${name}</button>`)
    .join("");
  let body = "";
  if (tab === "General") {
    const detected = S.runtimes.length
      ? `<div class="detected">${S.runtimes.map((path) => `<button data-action="use-runtime" data-path="${esc(path)}" title="${esc(path)}">${esc(path)}</button>`).join("")}</div>`
      : "";
    body = `<section class="settings-content">
      <div class="setting-row"><div><h2>VM folder</h2><p>Installed VMs and their disks live under this folder.</p><input id="settings-root" value="${esc(S.settings.vm_root)}" spellcheck="false"></div></div>
      <div class="setting-row"><div><h2>Runtime folder</h2><p>QEMU, the graphics device and reims-util. Detected automatically when possible.</p><div class="field-row"><input id="settings-runtime" value="${esc(S.settings.runtime)}" spellcheck="false"><button class="button" data-action="detect-runtime">Detect</button></div>${detected}</div></div>
      <div class="setting-row"><div><h2>Wordmark animation</h2><p>Turn the slow sheen off for a quieter window.</p></div><label class="preference-toggle"><input id="settings-animations" type="checkbox" ${S.settings.animations ? "checked" : ""}><span><b>Animate</b></span></label></div>
      <div class="actions"><button class="button primary" data-action="save-global">Save</button></div>
    </section>`;
  } else if (tab === "VM") {
    const vm = activeVm();
    body = vm
      ? `<section class="settings-content">
        <div class="setting-row"><div><h2>${esc(vm.name)}</h2><p class="mono">${esc(vm.directory)}</p></div><span class="status ${statusClass(vm)}"><i></i>${vm.running ? "running" : "stopped"}</span></div>
        <div class="fields">
          <label class="field">vCPU<input id="vm-cpus" type="number" min="2" max="64" value="${vm.cpus}"></label>
          <label class="field">Memory (MiB)<input id="vm-memory" type="number" min="4096" max="262144" step="1024" value="${vm.memory_mib}"></label>
          <label class="field">Resolution<input id="vm-resolution" value="${esc(vm.resolution)}"></label>
          <label class="field">SSH port<input id="vm-ssh" type="number" min="1024" max="65535" value="${vm.ssh_port}"></label>
          <label class="field">Guest shell<select id="vm-shell"><option value="posix" ${vm.guest_shell === "posix" ? "selected" : ""}>posix</option><option value="cmd" ${vm.guest_shell === "cmd" ? "selected" : ""}>cmd</option></select></label>
          <label class="field">Audio<select id="vm-audio"><option value="true" ${vm.audio ? "selected" : ""}>on</option><option value="false" ${!vm.audio ? "selected" : ""}>off</option></select></label>
          <label class="field full">Port forwards<input id="vm-hostfwd" value="${esc((vm.hostfwd || []).join(", "))}" placeholder="3000:3000, 8080:80"><small>Host:guest pairs, comma separated.</small></label>
        </div>
        <div class="actions"><button class="button primary" data-action="save-vm" data-path="${esc(vm.config)}">Save</button></div>
      </section>`
      : `<div class="market-empty">Open a VM tab to edit its settings.</div>`;
  } else {
    body = `<section class="settings-content">
      <div class="settings-about-row"><span>Application</span><b>macos-vm</b></div>
      <div class="settings-about-row"><span>License</span><b>AGPL-3.0-or-later</b></div>
      <div class="settings-about-row"><span>Repository</span><b>github.com/rozsazoltan/macos-vm</b></div>
      <p class="muted">QEMU and the graphics runtime are external components; this app manages them and the VM folders.</p>
    </section>`;
  }
  return `<div class="page narrow">
    <button class="back-button" data-action="home">← back to homepage</button>
    <div><span class="eyebrow">SETTINGS</span><h1>Settings</h1></div>
    <nav class="settings-tabs" role="tablist" aria-label="Settings sections">${tabs}</nav>
    ${body}
  </div>`;
}

function renderModal() {
  const host = document.getElementById("modal");
  if (!S.modal) {
    host.innerHTML = "";
    return;
  }
  if (S.modal.type === "chooser") {
    const rows = S.vms
      .map((vm) => `<button class="landing-row" data-action="open-tab" data-path="${esc(vm.config)}"><span class="badge small">${esc(initial(vm.name))}</span><span>${esc(vm.name)}</span><small>${vm.running ? "running" : "stopped"}</small></button>`)
      .join("");
    host.innerHTML = `<div class="backdrop" data-action="backdrop-close"><div class="dialog" role="dialog" aria-modal="true" aria-label="Open a VM">
      <div class="dialog-title"><div><span class="eyebrow">NEW TAB</span><h2>Open a VM</h2></div><button class="icon-button" data-action="close-modal" aria-label="Close">${icon.close}</button></div>
      <div class="landing-list">${rows || '<div class="landing-empty">No VMs installed yet.</div>'}</div>
      <div class="dialog-actions"><button class="button" data-action="open-market">Browse marketplace</button><button class="button" data-action="close-modal">Cancel</button></div>
    </div></div>`;
    return;
  }
  const version = S.versions.find((item) => item.slug === S.modal.slug);
  if (!version) {
    S.modal = null;
    host.innerHTML = "";
    return;
  }
  const job = S.install;
  if (job && (job.running || job.done)) {
    const log = (job.log || []).slice(-14).join("\n");
    host.innerHTML = `<div class="backdrop"><div class="dialog" role="dialog" aria-modal="true" aria-label="Installing macOS">
      <div class="dialog-title"><div><span class="eyebrow">INSTALLING</span><h2>macOS ${esc(version.name)}</h2></div></div>
      <p class="muted">${esc(job.phase || "")}</p>
      <pre class="modal-log">${esc(log)}</pre>
      ${job.error ? `<div class="notice warn">${esc(job.error)}</div>` : ""}
      <div class="dialog-actions">${job.done ? `<button class="button primary" data-action="close-modal">Close</button>` : `<button class="button" data-action="close-modal">Hide</button>`}</div>
    </div></div>`;
    return;
  }
  host.innerHTML = `<div class="backdrop" data-action="close-modal"><div class="dialog" role="dialog" aria-modal="true" aria-label="Install macOS">
    <div class="dialog-title"><div><span class="eyebrow">NEW VM</span><h2>macOS ${esc(version.name)}</h2></div><button class="icon-button" data-action="close-modal" aria-label="Close">${icon.close}</button></div>
    <div class="fields">
      <label class="field full">VM name<input id="install-name" value="${esc(`macOS-${version.name.replace(/\s+/g, "-")}`)}" spellcheck="false"></label>
      <label class="field">Disk (GiB)<input id="install-disk" type="number" min="64" max="2048" value="200"></label>
      <label class="field">vCPU<input id="install-cpus" type="number" min="2" max="64" value="8"></label>
      <label class="field">Memory (MiB)<input id="install-memory" type="number" min="4096" max="262144" step="1024" value="8192"></label>
      <label class="field">Resolution<input id="install-resolution" value="1920x1080"></label>
    </div>
    <div class="notice">This downloads the macOS ${esc(version.name)} recovery image from Apple and writes the VM under ${esc(S.settings.vm_root)}. It uses your local Weims runtime and can take several minutes.</div>
    <div class="dialog-actions"><button class="button" data-action="close-modal">Cancel</button><button class="button primary" data-action="start-install" data-slug="${esc(version.slug)}">Install</button></div>
  </div></div>`;
}

function read(name) {
  const node = document.getElementById(name);
  return node ? node.value.trim() : "";
}

async function openTab(path, start = true) {
  if (!vmFor(path)) return;
  if (!S.tabs.includes(path)) S.tabs.push(path);
  S.active = path;
  S.view = "vm";
  S.modal = null;
  render();
  if (start && !vmFor(path).running) await startVm(path);
}

async function startVm(path) {
  try {
    await api("/api/start", { config: path });
    await load();
  } catch (error) {
    toast(error.message, true);
  }
}

async function stopVm(path) {
  try {
    await api("/api/stop", { config: path });
    await load();
  } catch (error) {
    toast(error.message, true);
  }
}

async function runTest(path) {
  const project = read("test-project");
  const command = read("test-command");
  if (!project || !command) return toast("Project folder and command are required.", true);
  output(path, "project", project);
  output(path, "command", command);
  output(path, "test", "Starting the VM and injecting the project...");
  const node = document.getElementById("test-output");
  if (node) node.textContent = output(path, "test");
  try {
    const result = await api("/api/test", { config: path, project, command });
    output(path, "test", `${result.output || ""}\n\nExit code: ${result.code}`);
  } catch (error) {
    output(path, "test", `Failed: ${error.message}`);
  }
  const again = document.getElementById("test-output");
  if (again) again.textContent = output(path, "test");
}

async function refreshLog(path) {
  try {
    const result = await api("/api/log", { config: path });
    output(path, "console", result.log || "No log yet.");
    const node = document.getElementById("console");
    if (node) node.textContent = output(path, "console");
  } catch (error) {
    toast(error.message, true);
  }
}

async function saveGlobal() {
  const vmRoot = read("settings-root");
  const runtime = read("settings-runtime");
  const animations = document.getElementById("settings-animations")?.checked ?? true;
  if (!vmRoot) return toast("VM folder is required.", true);
  try {
    await api("/api/settings", { vm_root: vmRoot, runtime, animations });
    toast("Settings saved.");
    await load();
  } catch (error) {
    toast(error.message, true);
  }
}

async function saveVm(path) {
  const cpus = Number(read("vm-cpus"));
  const memory = Number(read("vm-memory"));
  const ssh = Number(read("vm-ssh"));
  const hostfwd = read("vm-hostfwd")
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
  try {
    await api("/api/config", {
      config: path,
      cpus,
      memory_mib: memory,
      resolution: read("vm-resolution"),
      ssh_port: ssh,
      guest_shell: read("vm-shell"),
      audio: read("vm-audio") === "true",
      hostfwd,
    });
    toast("VM settings saved.");
    await load();
  } catch (error) {
    toast(error.message, true);
  }
}

async function finishWizard() {
  const vmRoot = read("wizard-root") || S.draftRoot;
  const runtime = read("wizard-runtime") || S.draftRuntime;
  if (!vmRoot) return toast("Choose a VM folder.", true);
  try {
    await api("/api/settings", { vm_root: vmRoot, runtime, animations: true });
    await load();
    toast("Workspace ready.");
  } catch (error) {
    toast(error.message, true);
  }
}

function pollInstall() {
  if (S.installPoll) return;
  S.installPoll = setInterval(async () => {
    try {
      const job = await api("/api/install");
      S.install = job;
      renderModal();
      if (job.done) {
        clearInterval(S.installPoll);
        S.installPoll = null;
        if (job.error) toast(job.error, true);
        await load();
        if (job.config) await openTab(job.config, true);
        S.modal = null;
        renderModal();
      }
    } catch (error) {
      clearInterval(S.installPoll);
      S.installPoll = null;
      toast(error.message, true);
    }
  }, 1200);
}

function startInstall(slug) {
  const name = read("install-name");
  const disk = Number(read("install-disk"));
  const cpus = Number(read("install-cpus"));
  const memory = Number(read("install-memory"));
  const resolution = read("install-resolution");
  if (!name) return toast("VM name is required.", true);
  S.install = { running: true, phase: "Preparing", log: [] };
  renderModal();
  api("/api/install", { version: slug, name, disk_gib: disk, cpus, memory_mib: memory, resolution })
    .then((job) => {
      S.install = job;
      renderModal();
      pollInstall();
    })
    .catch((error) => {
      S.install = { running: false, done: true, error: error.message, log: [error.message] };
      renderModal();
      toast(error.message, true);
    });
}

document.addEventListener("click", (event) => {
  const node = event.target.closest("[data-action]");
  if (!node) return;
  const action = node.dataset.action;
  const path = node.dataset.path;
  switch (action) {
    case "home":
      S.view = "home";
      S.modal = null;
      render();
      break;
    case "marketplace":
      S.view = "market";
      S.modal = null;
      render();
      break;
    case "open-market":
      S.view = "market";
      S.modal = null;
      render();
      break;
    case "settings":
    case "open-settings":
      S.view = "settings";
      S.modal = null;
      render();
      break;
    case "new-tab":
      S.modal = { type: "chooser" };
      renderModal();
      break;
    case "open-tab":
      openTab(path);
      break;
    case "close-tab":
      S.tabs = S.tabs.filter((item) => item !== path);
      if (S.active === path) S.active = S.tabs[0] || null;
      if (!S.active) S.view = "home";
      render();
      break;
    case "start-vm":
      startVm(path);
      break;
    case "stop-vm":
      stopVm(path);
      break;
    case "run-test":
      runTest(path);
      break;
    case "refresh-log":
      refreshLog(path);
      break;
    case "vm-settings":
      S.settingsTab = "VM";
      S.view = "settings";
      render();
      break;
    case "settings-tab":
      S.settingsTab = node.dataset.tab;
      render();
      break;
    case "save-global":
      saveGlobal();
      break;
    case "save-vm":
      saveVm(path);
      break;
    case "detect-runtime":
      if (S.runtimes[0]) {
        const input = document.getElementById("settings-runtime");
        if (input) input.value = S.runtimes[0];
        toast("Runtime found.");
      } else {
        toast("No runtime found. Point to the Weims runtime folder manually.", true);
      }
      break;
    case "use-runtime": {
      const input = document.getElementById(S.onboarded ? "settings-runtime" : "wizard-runtime");
      if (input) input.value = path;
      break;
    }
    case "wizard-next":
      if (S.onboardStep === 1) {
        const root = read("wizard-root");
        if (!root) return toast("Choose a VM folder.", true);
        S.draftRoot = root;
      } else if (S.onboardStep === 2) {
        S.draftRuntime = read("wizard-runtime");
      }
      S.onboardStep = Math.min(2, S.onboardStep + 1);
      render();
      break;
    case "wizard-back":
      S.onboardStep = Math.max(0, S.onboardStep - 1);
      render();
      break;
    case "wizard-finish":
      finishWizard();
      break;
    case "install-version":
      S.modal = { type: "install", slug: node.dataset.slug };
      renderModal();
      break;
    case "start-install":
      startInstall(node.dataset.slug);
      break;
    case "close-modal":
      S.modal = null;
      renderModal();
      break;
    case "backdrop-close":
      if (event.target === node) {
        S.modal = null;
        renderModal();
      }
      break;
  }
});

document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && S.modal) {
    S.modal = null;
    renderModal();
  }
});

load().catch((error) => toast(error.message, true));
