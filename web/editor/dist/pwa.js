// Service worker registration and update notification for the Hipparchia Web Editor PWA.
// Uses only relative URLs so the editor works under /hipparchia/web-editor/ on
// GitHub Pages, at /web-editor/ on a custom domain, or locally under /editor/.
const SW_READY_TIMEOUT_MS = 4000;
let updateBannerShown = false;
let reloadingForUpdate = false;
function showUpdateNotice(waitingWorker) {
    if (updateBannerShown)
        return;
    updateBannerShown = true;
    const bar = document.createElement("div");
    bar.id = "pwa-update-notice";
    bar.setAttribute("role", "status");
    bar.setAttribute("aria-live", "polite");
    Object.assign(bar.style, {
        position: "fixed",
        right: "8px",
        bottom: "30px",
        zIndex: "9999",
        display: "flex",
        alignItems: "center",
        gap: "8px",
        padding: "4px 8px",
        background: "var(--surface, #181818)",
        color: "var(--fg, #ffffff)",
        border: "1px solid var(--fg, #ffffff)",
        fontFamily: "var(--font-mono, monospace)",
        fontSize: "var(--font-size, 13px)",
        lineHeight: "var(--line-height, 20px)",
    });
    const label = document.createElement("span");
    label.textContent = "UPDATE AVAILABLE";
    const reloadBtn = document.createElement("button");
    reloadBtn.type = "button";
    reloadBtn.className = "tbtn";
    reloadBtn.textContent = "[RELOAD]";
    reloadBtn.style.fontWeight = "700";
    reloadBtn.style.textDecoration = "underline";
    reloadBtn.addEventListener("click", () => {
        reloadBtn.disabled = true;
        reloadBtn.textContent = "[RELOADING...]";
        if (!reloadingForUpdate) {
            reloadingForUpdate = true;
            navigator.serviceWorker.addEventListener("controllerchange", () => {
                window.location.reload();
            }, { once: true });
        }
        waitingWorker.postMessage({ type: "SKIP_WAITING" });
    });
    const dismissBtn = document.createElement("button");
    dismissBtn.type = "button";
    dismissBtn.className = "tbtn";
    dismissBtn.textContent = "[X]";
    dismissBtn.setAttribute("aria-label", "Dismiss update notice");
    dismissBtn.addEventListener("click", () => {
        bar.remove();
    });
    bar.append(label, reloadBtn, dismissBtn);
    document.body.appendChild(bar);
}
function wireUpdateListeners(registration, hadController) {
    if (registration.waiting && hadController) {
        showUpdateNotice(registration.waiting);
    }
    registration.addEventListener("updatefound", () => {
        const installing = registration.installing;
        if (!installing)
            return;
        installing.addEventListener("statechange", () => {
            if (installing.state === "installed" &&
                navigator.serviceWorker.controller &&
                hadController) {
                showUpdateNotice(installing);
            }
        });
    });
}
function waitForControllerClaim(timeoutMs) {
    if (navigator.serviceWorker.controller) {
        return Promise.resolve();
    }
    return new Promise((resolve) => {
        let settled = false;
        const done = () => {
            if (settled)
                return;
            settled = true;
            window.clearTimeout(timer);
            navigator.serviceWorker.removeEventListener("controllerchange", done);
            resolve();
        };
        const timer = window.setTimeout(done, timeoutMs);
        navigator.serviceWorker.addEventListener("controllerchange", done, {
            once: true,
        });
    });
}
/**
 * Register the editor-scoped service worker (`./sw.js`, scope `./`).
 * On a first visit (no active controller yet), waits briefly for the worker to
 * install and claim the page before returning so the compiler worker's first
 * download of `rustc.wasm` and `sysroot.bundle` flows through the service
 * worker and is cached for offline / repeat visits without double-fetching.
 */
export async function ensureServiceWorkerReady() {
    if (!("serviceWorker" in navigator))
        return;
    const hadController = Boolean(navigator.serviceWorker.controller);
    try {
        const registration = await navigator.serviceWorker.register("./sw.js", {
            scope: "./",
            updateViaCache: "none",
        });
        wireUpdateListeners(registration, hadController);
        if (!hadController) {
            await Promise.race([
                navigator.serviceWorker.ready.then(() => waitForControllerClaim(SW_READY_TIMEOUT_MS)),
                new Promise((resolve) => window.setTimeout(resolve, SW_READY_TIMEOUT_MS)),
            ]);
        }
    }
    catch {
        // Non-secure contexts or restricted browsing modes may disallow SWs;
        // the editor still runs normally over the network.
    }
}
