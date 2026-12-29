/** Reports what it can reach, and grows when the plugin tells it to. */
export const PAGE = `<style>
  body { margin: 0; padding: 12px; font: 14px system-ui; color: light-dark(#18181b, #fafafa); }
  li { padding: 4px 0; }
  li:hover { color: #2563eb; }
</style>
<h3>A page of the plugin</h3>
<ul id="lines"><li>One</li><li>Two</li></ul>
<input placeholder="Type here">
<a id="away" href="https://example.com/">A link that leads away</a>
<script>
  const attempt = (work) => { try { return String(work()); } catch (error) { return error.name; } };
  addEventListener("message", ({ data }) => {
    if (data.type === "leave") location.href = "https://example.com/";
    if (data.type === "reload") location.reload();
    if (data.type === "echo") parent.postMessage(data, "*");
    if (data.type === "odd") parent.postMessage({ big: 1n }, "*");
    if (data.type !== "grow") return;
    const line = document.createElement("li");
    line.textContent = "One more";
    document.getElementById("lines").append(line);
  });
  const report = {
    platform: document.documentElement.dataset.paseoPlatform,
    origin: attempt(() => origin),
    storage: attempt(() => localStorage.length),
    cookie: attempt(() => document.cookie),
    dark: matchMedia("(prefers-color-scheme: dark)").matches,
    native: attempt(() => typeof webkit.messageHandlers.paseo),
    parentDocument: attempt(() => parent === window ? "self" : parent.document.title),
  };
  fetch("https://example.com/").then(() => "reached", (error) => error.name).then((network) => {
    parent.postMessage({ ...report, network }, "*");
    setTimeout(() => { throw new Error("A script error of the page"); });
  });
</script>`;
