// The demo lives on one morning: Tuesday, 22 December 2026, 9:41.

export const NOW = new Date(2026, 11, 22, 9, 41);

export const at = (daysAgo, hm) => {
  const [h, m] = hm.split(":");
  const d = new Date(NOW);
  d.setDate(d.getDate() - daysAgo);
  d.setHours(+h, +m, 0, 0);
  return d;
};

export const hm = (d) => `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;

/** Days from then to now; negative for the future. */
export const dayGap = (d) =>
  Math.round(
    (new Date(NOW.getFullYear(), NOW.getMonth(), NOW.getDate()) -
      new Date(d.getFullYear(), d.getMonth(), d.getDate())) /
      864e5,
  );
