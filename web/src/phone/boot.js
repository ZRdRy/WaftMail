// Loads the demo in the visitor's language. The words are part of the script, which exists once per language,
// so a visitor fetches only one of them.

if (document.documentElement.lang === "en") {
  document.title = "Waft for phones";
  import("./main.js?en");
} else import("./main.js");
