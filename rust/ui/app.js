const $ = (id) => document.getElementById(id);
let vms = [];
let current = null;
let refreshTimer = null;

async function api(path, body) {
  const options = body === undefined
    ? {}
    : { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
  const response = await fetch(path, options);
  const data = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(data.error || response.statusText);
  return data;
}

function toast(message, error = false) {
  const node = $("toast");
  node.textContent = message;
  node.classList.toggle("err", error);
  node.classList.add("show");
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => node.classList.remove("show"), 4200);
}

function renderList() {
  const list = $("vms");
  list.replaceChildren();
  for (const vm of vms) {
    const button = document.createElement("button");
    button.className = "vm" + (current && current.config === vm.config ? " active" : "");
    const dot = document.createElement("span");
    dot.className = "dot" + (vm.running ? " on" : "");
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = vm.name;
    button.append(dot, name);
    button.onclick = () => select(vm);
    list.append(button);
  }
  if (!vms.length) {
    const empty = document.createElement("div");
    empty.className = "section-label";
    empty.textContent = "No profiles yet";
    list.append(empty);
  }
}

function renderDetails() {
  const vm = current;
  $("title").textContent = vm ? vm.name : "Select a VM";
  $("subtitle").textContent = vm ? vm.directory : "A small manager for macOS guests on Windows.";
  $("start").disabled = !vm || vm.running;
  $("stop").disabled = !vm || !vm.running;
  $("run-test").disabled = !vm;
  if (!vm) return;
  $("d-status").textContent = vm.status + (vm.running ? "" : " (no QMP)");
  $("d-cpu").textContent = `${vm.cpus} cores`;
  $("d-memory").textContent = `${Math.round(vm.memory_mib / 1024)} GiB`;
  $("d-resolution").textContent = vm.resolution;
  $("d-ssh").textContent = `127.0.0.1:${vm.ssh_port}`;
  $("d-dir").textContent = vm.directory;
  $("d-dir").title = vm.directory;
}

function select(vm) {
  current = vm;
  renderList();
  renderDetails();
  $("test-output").textContent = "No run yet.";
  loadLog();
  clearInterval(refreshTimer);
  refreshTimer = setInterval(loadLog, 4000);
}

async function load() {
  try {
    const data = await api("/api/vms");
    vms = data.vms;
    if (current) current = vms.find((vm) => vm.config === current.config) || null;
    renderList();
    renderDetails();
  } catch (error) {
    toast(error.message, true);
  }
}

async function loadLog() {
  if (!current) return;
  try {
    const data = await api("/api/log", { config: current.config });
    $("log").textContent = data.log || "(log is empty)";
    $("log").scrollTop = $("log").scrollHeight;
  } catch (error) {
    $("log").textContent = error.message;
  }
}

$("start").onclick = async () => {
  if (!current) return;
  try {
    await api("/api/start", { config: current.config });
    toast("VM started");
    await load();
  } catch (error) {
    toast(error.message, true);
  }
};

$("stop").onclick = async () => {
  if (!current) return;
  try {
    const result = await api("/api/stop", { config: current.config });
    toast(result.message || "Stopped");
    await load();
  } catch (error) {
    toast(error.message, true);
  }
};

$("refresh-log").onclick = loadLog;

$("run-test").onclick = async () => {
  if (!current) return;
  const project = $("project").value.trim();
  const command = $("command").value.trim();
  if (!project || !command) {
    toast("Project folder and command are required", true);
    return;
  }
  const button = $("run-test");
  button.disabled = true;
  button.textContent = "Running...";
  $("test-output").textContent = "Starting VM if needed, injecting project, running command...";
  try {
    const result = await api("/api/test", { config: current.config, project, command });
    $("test-output").textContent = (result.output || "(no output)") + `\n\nExit code: ${result.code}`;
    toast(result.ok ? "Tests passed" : `Tests failed (${result.code})`, !result.ok);
  } catch (error) {
    $("test-output").textContent = error.message;
    toast(error.message, true);
  } finally {
    button.disabled = false;
    button.textContent = "Inject and run";
    await load();
  }
};

$("new-vm").onclick = async () => {
  const dir = prompt("VM folder (absolute path):", "D:\\VMs\\macOS");
  if (!dir) return;
  const name = prompt("VM name:", "macOS") || "macOS";
  try {
    const result = await api("/api/init", { dir, name });
    toast("Profile created");
    await load();
    const vm = vms.find((item) => item.config === result.config);
    if (vm) select(vm);
  } catch (error) {
    toast(error.message, true);
  }
};

load();
setInterval(load, 8000);
