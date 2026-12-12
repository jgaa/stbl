for (const diagram of document.querySelectorAll("[data-stbl-mermaid]")) {
    const image = diagram.querySelector("img");
    const source = diagram.querySelector("template").content.firstElementChild.cloneNode(true);
    const code = source.querySelector("code");
    const controls = document.createElement("div");
    const toggle = document.createElement("button");
    const copy = document.createElement("button");
    const status = document.createElement("span");

    toggle.type = copy.type = "button";
    toggle.textContent = "Show source";
    copy.textContent = "Copy source";
    status.setAttribute("role", "status");

    function showSource(visible) {
        if (visible) {
            image.replaceWith(source);
        } else {
            source.replaceWith(image);
        }
        toggle.textContent = visible ? "Show diagram" : "Show source";
    }

    toggle.addEventListener("click", () => {
        showSource(image.isConnected);
        status.textContent = "";
    });

    copy.addEventListener("click", async () => {
        try {
            await navigator.clipboard.writeText(code.textContent);
            status.textContent = " Source copied.";
        } catch {
            showSource(true);
            const range = document.createRange();
            range.selectNodeContents(code);
            const selection = window.getSelection();
            selection.removeAllRanges();
            selection.addRange(range);
            status.textContent = document.execCommand("copy")
                ? " Source copied."
                : " Source selected. Use your browser’s copy command.";
        }
    });

    controls.append(toggle, " ", copy, status);
    diagram.append(controls);
}
