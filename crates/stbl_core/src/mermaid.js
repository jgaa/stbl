const styles = document.createElement("style");
styles.textContent = `
    .stbl-mermaid {
        position: relative;
    }
    .stbl-mermaid > pre {
        box-sizing: border-box;
        padding-block-start: 3rem;
    }
    .stbl-mermaid-controls {
        position: absolute;
        inset: 0.35rem 0.35rem auto auto;
        display: flex;
        gap: 0.25rem;
        opacity: 0.6;
    }
    .stbl-mermaid:hover .stbl-mermaid-controls,
    .stbl-mermaid:focus-within .stbl-mermaid-controls {
        opacity: 1;
    }
    .stbl-mermaid-controls button {
        display: grid;
        place-items: center;
        width: 2rem;
        height: 2rem;
        padding: 0;
        border: 1px solid #d5d9de;
        border-radius: 0.35rem;
        background: #fff;
        color: #38414a;
        cursor: pointer;
    }
    .stbl-mermaid-controls button:hover {
        background: #edf2f7;
    }
    .stbl-mermaid-controls button:focus-visible {
        outline: 2px solid #00529a;
        outline-offset: 2px;
    }
    .stbl-mermaid-status:not(:empty) {
        position: absolute;
        inset: calc(100% + 0.25rem) 0 auto auto;
        width: max-content;
        max-width: 14rem;
        padding: 0.25rem 0.45rem;
        border: 1px solid #d5d9de;
        border-radius: 0.35rem;
        background: #fff;
        color: #38414a;
        font-size: 0.8rem;
    }
    @media (pointer: coarse) {
        .stbl-mermaid-controls {
            opacity: 1;
        }
        .stbl-mermaid-controls button {
            width: 2.75rem;
            height: 2.75rem;
        }
        .stbl-mermaid > pre {
            padding-block-start: 3.5rem;
        }
    }
`;
document.head.append(styles);

const icons = {
    code: "M5 6l-4 4 4 4m10-8 4 4-4 4M12 3l-4 14",
    diagram: "M2 3h16v14H2zM5 13l4-4 3 3 2-2 2 3M5 7h1",
    copy: "M7 6h10v12H7zM13 6V2H3v12h4",
};
const svgNamespace = "http://www.w3.org/2000/svg";

function iconButton() {
    const button = document.createElement("button");
    button.type = "button";
    const icon = document.createElementNS(svgNamespace, "svg");
    icon.setAttribute("viewBox", "0 0 20 20");
    icon.setAttribute("width", "17");
    icon.setAttribute("height", "17");
    icon.setAttribute("aria-hidden", "true");
    const path = document.createElementNS(svgNamespace, "path");
    path.setAttribute("fill", "none");
    path.setAttribute("stroke", "currentColor");
    path.setAttribute("stroke-width", "1.5");
    path.setAttribute("stroke-linecap", "round");
    path.setAttribute("stroke-linejoin", "round");
    icon.append(path);
    button.append(icon);
    return button;
}

function setButton(button, label, icon) {
    button.title = label;
    button.setAttribute("aria-label", label);
    button.querySelector("path").setAttribute("d", icons[icon]);
}

for (const diagram of document.querySelectorAll("[data-stbl-mermaid]")) {
    const image = diagram.querySelector("img");
    const source = diagram.querySelector("template").content.firstElementChild.cloneNode(true);
    const code = source.querySelector("code");
    const controls = document.createElement("div");
    const toggle = iconButton();
    const copy = iconButton();
    const status = document.createElement("span");

    controls.className = "stbl-mermaid-controls";
    status.className = "stbl-mermaid-status";
    status.setAttribute("role", "status");
    setButton(toggle, "Show source", "code");
    setButton(copy, "Copy source", "copy");

    function showSource(visible) {
        if (visible) {
            image.replaceWith(source);
        } else {
            source.replaceWith(image);
        }
        setButton(toggle, visible ? "Show diagram" : "Show source", visible ? "diagram" : "code");
    }

    toggle.addEventListener("click", () => {
        showSource(image.isConnected);
        status.textContent = "";
    });

    copy.addEventListener("click", async () => {
        try {
            await navigator.clipboard.writeText(code.textContent);
            status.textContent = "Source copied.";
        } catch {
            showSource(true);
            const range = document.createRange();
            range.selectNodeContents(code);
            const selection = window.getSelection();
            selection.removeAllRanges();
            selection.addRange(range);
            status.textContent = document.execCommand("copy")
                ? "Source copied."
                : "Source selected. Use your browser’s copy command.";
        }
    });

    controls.append(toggle, copy, status);
    diagram.append(controls);
}
