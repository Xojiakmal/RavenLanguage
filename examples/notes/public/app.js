// Muhim ish oldidan so'raydi: <form data-confirm="Savol?">
document.addEventListener("submit", (e) => {
    const question = e.target.dataset.confirm;
    if (question && !confirm(question)) e.preventDefault();
});

// <section id="..." data-live="/live">: server xabar bersa, shu qism yangilanadi.
const live = document.querySelector("[data-live]");

async function refresh() {
    const res = await fetch(location.href);
    // Sessiya tugagan bo'lsa, server /login ga yuboradi.
    if (res.redirected) return location.assign(res.url);
    if (!res.ok) return;
    const page = new DOMParser().parseFromString(await res.text(), "text/html");
    const fresh = page.getElementById(live.id);
    if (fresh) live.replaceChildren(...fresh.childNodes);
}

function connect(wait) {
    const url = new URL(live.dataset.live, location.href);
    url.protocol = url.protocol.replace("http", "ws");
    const ws = new WebSocket(url);
    let opened = false;
    ws.onopen = () => {
        opened = true;
        // Aloqa uzilgan paytdagi o'zgarishlar ham ko'rinsin.
        if (wait) refresh().catch(() => {});
    };
    ws.onmessage = () => refresh().catch(() => {});
    ws.onclose = () => {
        const next = opened ? 1000 : Math.min((wait || 500) * 2, 30000);
        setTimeout(connect, next, next);
    };
}

if (live) connect(0);
