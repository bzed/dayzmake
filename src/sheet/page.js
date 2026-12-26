"use strict";
// Without this script the lists, the plans, the tables and the links work; it adds the controls.
const by = (id) => document.getElementById(id);
// the search reads "/" as "\\" and ignores the case
const plain = (text) => text.toLowerCase().replaceAll("/", "\\");
const root = document.body.dataset.root;
const MOST_HITS = 200;

const controls = by("controls");
controls.hidden = false;
controls.addEventListener("submit", (event) => event.preventDefault());

const scale = by("scale");
// the page sets the first value; a reload can keep what was chosen
scale.value = document.documentElement.dataset.scale;
scale.addEventListener("input", () => {
  document.documentElement.dataset.scale = scale.value;
});

const find = by("find");
const show = by("show");
if (find && show && Array.isArray(window.models)) {
  // [slug, path, classes, flags, group]
  const wanted = {
    in: "i", out: "o", corrected: "c", outdated: "u", differ: "d",
  };
  const filter = () => {
    const words = plain(find.value).split(/\s+/).filter(Boolean);
    const flag = wanted[show.value];
    const active = words.length > 0 || flag !== undefined;
    by("group").hidden = active;
    by("hits").hidden = !active;
    if (!active) return;
    const found = window.models.filter(([, path, classes, flags]) => {
      const text = plain(`${path} ${classes}`);
      return (flag === undefined || flags.includes(flag)) && words.every((w) => text.includes(w));
    });
    by("found").textContent = found.length === 1 ? "1 model" : `${found.length} models`;
    by("more").textContent = found.length > MOST_HITS ? `The list shows the first ${MOST_HITS}.` : "";
    by("list").replaceChildren(...found.slice(0, MOST_HITS).map(([slug, path, , , group]) => {
      const item = document.createElement("li");
      const link = document.createElement("a");
      link.href = `${root}m/${slug}.html`;
      link.textContent = path;
      item.append(link, ` (${group})`);
      return item;
    }));
  };
  find.addEventListener("input", filter);
  show.addEventListener("input", filter);
  filter();
}

document.addEventListener("pointermove", (event) => {
  const stack = event.target.closest?.(".plan-stack");
  const place = by("place");
  if (!stack) {
    place.textContent = "";
    return;
  }
  const box = stack.getBoundingClientRect();
  const [west, north, width, depth] = stack.dataset.bounds.split(" ").map(Number);
  const x = west + ((event.clientX - box.left) / box.width) * width;
  const z = north - ((event.clientY - box.top) / box.height) * depth;
  place.textContent = `x ${x.toFixed(2)}, z ${z.toFixed(2)}`;
});

for (const code of document.querySelectorAll("code.path")) {
  code.tabIndex = 0;
  code.setAttribute("role", "button");
  code.title = "Click to copy";
}
const copy = async (code) => {
  getSelection().selectAllChildren(code);
  try {
    await navigator.clipboard.writeText(code.textContent);
    code.classList.add("copied");
    setTimeout(() => code.classList.remove("copied"), 900);
  } catch {
    // no clipboard here: the path stays selected, Ctrl+C copies it
  }
};
document.addEventListener("click", (event) => {
  const code = event.target.closest?.("code.path");
  if (code) copy(code);
});
document.addEventListener("keydown", (event) => {
  if ((event.key === "Enter" || event.key === " ") && event.target.matches?.("code.path")) {
    event.preventDefault();
    copy(event.target);
  }
});
