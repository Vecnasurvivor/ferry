// Copy buttons, and the hero button that points at the right download for this visitor.
for (const button of document.querySelectorAll(".copy")) {
  button.addEventListener("click", async () => {
    const text = button.previousElementSibling.textContent;
    try {
      await navigator.clipboard.writeText(text);
      button.textContent = "Copied";
    } catch {
      button.textContent = "Select it";
    }
    setTimeout(() => (button.textContent = "Copy"), 1800);
  });
}

const ua = navigator.userAgent;
const hero = document.getElementById("hero-download");
if (/Android/i.test(ua)) {
  hero.textContent = "Download the phone app";
  hero.href = "https://github.com/Vecnasurvivor/ferry/releases/latest/download/ferry-android.apk";
} else if (/Windows/i.test(ua)) {
  hero.textContent = "Download for Windows";
  hero.href = "https://github.com/Vecnasurvivor/ferry/releases/latest/download/Ferry-Setup.exe";
} else if (/Linux/i.test(ua)) {
  hero.textContent = "Download for Linux";
  hero.href = "#linux";
}
