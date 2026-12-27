// Dates the way the app writes them in English.

import { dayGap, hm } from "./clock.js";

const WD = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTH = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

export const monthDay = (d) => `${MONTH[d.getMonth()]} ${d.getDate()}`;

export const shortTime = (d) => {
  const g = dayGap(d);
  return g === 0 ? hm(d) : g === 1 ? "Yesterday" : g < 7 && g > 0 ? WD[d.getDay()] : monthDay(d);
};

export const fullTime = (d) => {
  const g = dayGap(d);
  return `${g === 0 ? "Today" : g === 1 ? "Yesterday" : `${WD[d.getDay()]}, ${monthDay(d)}`} ${hm(d)}`;
};

export const futureTime = (d) => {
  const g = -dayGap(d);
  return `${g === 0 ? (d.getHours() >= 18 ? "Tonight" : "Today") : g === 1 ? "Tomorrow" : g < 7 ? WD[d.getDay()] : monthDay(d)} ${hm(d)}`;
};

export const groupOf = (d) => {
  const g = dayGap(d);
  return g <= 0 ? "Today" : g === 1 ? "Yesterday" : g < 7 ? "Last 7 days" : "Earlier";
};

/** A day in the wheel for picking a time. */
export const dayName = (d) => {
  const g = -dayGap(d);
  return g === 0 ? "Today" : g === 1 ? "Tomorrow" : `${WD[d.getDay()]}, ${monthDay(d)}`;
};

export const longDate = (d) => d.toLocaleDateString("en-US", { month: "long", day: "numeric", year: "numeric" });

/** On the lock screen. */
export const dayLine = (d) => d.toLocaleDateString("en-US", { weekday: "long", month: "long", day: "numeric" });
