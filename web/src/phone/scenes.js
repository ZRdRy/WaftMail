// Pictures for the made-up mail, drawn here so that nothing has to be loaded.

/** Plain text as paragraphs. */
export const P = (s) =>
  s
    .trim()
    .split(/\n\s*\n/)
    .map((p) => `<p>${p.trim().replace(/\n/g, "<br>")}</p>`)
    .join("");

/** A small landscape by the water; six of them. */
export const scene = (n) => {
  const sky = [
    ["#ffd9b0", "#f7a072", "#7d6b91"],
    ["#bfe3ff", "#7fb8e8", "#3a6ea5"],
    ["#fde2c8", "#e8a28c", "#5b5f8d"],
    ["#d7f0ee", "#8fc9c7", "#2f6f77"],
    ["#1f2a55", "#4a4f8c", "#d98b6a"],
    ["#e6ecf5", "#b4c4da", "#5f7899"],
  ][n % 6];
  const ridge = [
    "0,150 60,96 110,128 170,70 240,124 300,92 400,140",
    "0,140 80,110 150,60 210,112 290,84 400,120",
    "0,126 70,140 140,98 220,128 310,76 400,130",
    "0,150 90,118 160,132 250,86 330,120 400,104",
    "0,132 60,112 150,130 230,96 320,122 400,110",
    "0,140 100,88 170,120 260,66 340,116 400,96",
  ][n % 6];
  const sun = [
    [290, 74, 20],
    [96, 60, 18],
    [210, 70, 24],
    [320, 56, 15],
    [130, 96, 22],
    [300, 58, 14],
  ][n % 6];
  return `<svg viewBox="0 0 400 300" preserveAspectRatio="xMidYMid slice"><defs><linearGradient id="sk${n}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${sky[0]}"/><stop offset=".62" stop-color="${sky[1]}"/></linearGradient><linearGradient id="wt${n}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${sky[1]}"/><stop offset="1" stop-color="${sky[2]}"/></linearGradient></defs><rect width="400" height="300" fill="url(#sk${n})"/><circle cx="${sun[0]}" cy="${sun[1]}" r="${sun[2]}" fill="#fff" opacity=".82"/><polygon points="${ridge} 400,190 0,190" fill="${sky[2]}" opacity=".55"/><polygon points="0,178 90,140 180,172 260,146 400,180 400,200 0,200" fill="${sky[2]}" opacity=".9"/><rect y="190" width="400" height="110" fill="url(#wt${n})"/><g stroke="#fff" stroke-opacity=".36" stroke-width="2" stroke-linecap="round"><path d="M${sun[0] - 30} 214h60M${sun[0] - 18} 230h36M${sun[0] - 40} 248h80M40 262h70M250 278h90"/></g></svg>`;
};

export const pics = {
  latency: (label) =>
    `<svg viewBox="0 0 340 170"><rect width="340" height="170" fill="#0f2350"/><g stroke="#2c4a8f" stroke-width="1"><path d="M30 130H320M30 95H320M30 60H320"/></g><path d="M30 46C70 50 90 66 124 74S190 108 226 118s60 8 94 9" fill="none" stroke="#5fd0ff" stroke-width="4" stroke-linecap="round"/><circle cx="320" cy="127" r="6" fill="#fff"/><text x="30" y="34" font-size="22" font-weight="700" fill="#fff" font-family="-apple-system">40 ms</text><text x="104" y="33" font-size="11" fill="#9db8ee" font-family="-apple-system">${label}</text></svg>`,
  sun: `<svg viewBox="0 0 160 92"><rect width="160" height="92" fill="#fde7c7"/><circle cx="52" cy="50" r="26" fill="#f59e0b"/><circle cx="92" cy="44" r="18" fill="#fbbf6a"/><rect x="0" y="74" width="160" height="18" fill="#d9a35b"/></svg>`,
  hills: `<svg viewBox="0 0 160 92"><rect width="160" height="92" fill="#d8efe6"/><path d="M0 70 40 34 74 60 110 22 160 66V92H0Z" fill="#2f8f6b"/><circle cx="130" cy="22" r="9" fill="#fff"/></svg>`,
  jumper: `<svg viewBox="0 0 340 150"><rect width="340" height="150" fill="#e9eef4"/><path d="M120 40l26-14h48l26 14 18 56-24 8-6-22v48h-76V82l-6 22-24-8Z" fill="#b5533c"/><path d="M146 26c4 12 44 12 48 0" fill="none" stroke="#8d3f2c" stroke-width="4"/></svg>`,
};
