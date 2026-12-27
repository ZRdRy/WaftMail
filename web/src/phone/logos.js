// The mail providers' own marks, the same files the desktop app uses. Each loads when it is first shown.

import aliyun from "../../../src/assets/providers/aliyun.svg";
import exmail from "../../../src/assets/providers/exmail.svg";
import fastmail from "../../../src/assets/providers/fastmail.svg";
import feishu from "../../../src/assets/providers/feishu.svg";
import gmail from "../../../src/assets/providers/gmail.svg";
import icloud from "../../../src/assets/providers/icloud.svg";
import imap from "../../../src/assets/providers/imap.svg";
import netease126 from "../../../src/assets/providers/netease126.svg";
import netease163 from "../../../src/assets/providers/netease163.svg";
import outlook from "../../../src/assets/providers/outlook.svg";
import qq from "../../../src/assets/providers/qq.svg";
import yahoo from "../../../src/assets/providers/yahoo.svg";
import zoho from "../../../src/assets/providers/zoho.svg";

export const LOGOS = {
  aliyun,
  exmail,
  fastmail,
  feishu,
  gmail,
  icloud,
  imap,
  netease126,
  netease163,
  outlook,
  qq,
  yahoo,
  zoho,
};
export const APP_ICON = "/icon-128.png";

/** For the style attribute of an element that shows a provider's mark. */
export const logo = (kind) =>
  `style="background-image:url('${LOGOS[kind].replace(/'/g, "%27").replace(/"/g, "%22")}')"`;
