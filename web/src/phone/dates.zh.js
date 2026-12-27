// Dates the way the app writes them in Chinese.

import { dayGap, hm } from "./clock.js";

const WD = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

export const monthDay = (d) => `${d.getMonth() + 1}月${d.getDate()}日`;

export const shortTime = (d) => {
  const g = dayGap(d);
  return g === 0 ? hm(d) : g === 1 ? "昨天" : g < 7 && g > 0 ? WD[d.getDay()] : monthDay(d);
};

export const fullTime = (d) => {
  const g = dayGap(d);
  return `${g === 0 ? "今天" : g === 1 ? "昨天" : `${monthDay(d)} ${WD[d.getDay()]}`} ${hm(d)}`;
};

export const futureTime = (d) => {
  const g = -dayGap(d);
  return `${g === 0 ? (d.getHours() >= 18 ? "今晚" : "今天") : g === 1 ? "明天" : g < 7 ? WD[d.getDay()] : monthDay(d)} ${hm(d)}`;
};

export const groupOf = (d) => {
  const g = dayGap(d);
  return g <= 0 ? "今天" : g === 1 ? "昨天" : g < 7 ? "近 7 天" : "更早";
};

/** A day in the wheel for picking a time. */
export const dayName = (d) => {
  const g = -dayGap(d);
  return g === 0 ? "今天" : g === 1 ? "明天" : `${monthDay(d)} ${WD[d.getDay()]}`;
};

export const longDate = (d) => `${d.getFullYear()}年${monthDay(d)}`;

/** On the lock screen. */
export const dayLine = (d) => `${monthDay(d)} ${WD[d.getDay()]}`;
