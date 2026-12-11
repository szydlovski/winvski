// Shared behaviour for every page of the winvski site.

// "Copy" on a terminal block copies its commands: the lines that start with "> ", without the prompt.
document.querySelectorAll(".terminal .copy").forEach(button => {
  button.addEventListener("click", async () => {
    const pre = button.closest(".terminal").querySelector("pre");
    const text = pre.innerText.split("\n").filter(l => l.startsWith("> ")).map(l => l.slice(2)).join("\n");
    await navigator.clipboard.writeText(text);
    button.textContent = "Copied";
    setTimeout(() => button.textContent = "Copy", 1500);
  });
});
