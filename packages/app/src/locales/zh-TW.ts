import { ZH_TW_POTATO } from './zh-TW.potato';
import { ZH_TW_POTATO_PAGE } from './zh-TW.potato-page';
import { ZH_TW_POTATO_ADVANCED } from './zh-TW.potato-advanced';
import { ZH_TW_POTATO_CHAT } from './zh-TW.potato-chat';
import { ZH_TW_POTATO_COMPUTER } from './zh-TW.potato-computer';
import { ZH_TW_POTATO_MORE } from './zh-TW.potato-more';
import { ZH_TW_POTATO_TEMPLATES } from './zh-TW.potato-templates';
import { ZH_TW_POTATO_WELCOME } from './zh-TW.potato-welcome';
import { ZH_TW_POTATO_WORKFLOWS } from './zh-TW.potato-workflows';
import { ZH_TW_PHONE_DISCORD } from './zh-TW.phone-discord';
import { ZH_TW_POTATO_SANDBOX } from './zh-TW.potato-sandbox';
import { ZH_TW_POTATO_NOTES } from './zh-TW.potato-notes';
import { ZH_TW_SETTINGS_PHONE } from './zh-TW.settings-phone';
import { ZH_TW_SWEEP } from './zh-TW.sweep';
import { ZH_TW_SPACES } from './zh-TW.spaces';
import { ZH_TW_VAULT } from './zh-TW.vault';
import { ZH_TW_SPACES_ERRORS } from './zh-TW.spaces-errors';

// Traditional Chinese (Taiwan) for the app's own words. The key is the English sentence exactly as the screen has it; the value is
// the same meaning in Traditional Chinese. A sentence that is not here is shown in English. Keep every {name} placeholder.
export const ZH_TW: Readonly<Record<string, string>> = {
  ...ZH_TW_VAULT, // before the rest, so a sentence another file already has keeps its wording
  ...ZH_TW_SPACES_ERRORS,
  ...ZH_TW_SPACES, // first, so a sentence another file already has keeps its wording
  ...ZH_TW_SWEEP,
  ...ZH_TW_SETTINGS_PHONE,
  ...ZH_TW_POTATO,
  ...ZH_TW_POTATO_PAGE,
  ...ZH_TW_POTATO_ADVANCED,
  ...ZH_TW_POTATO_CHAT,
  ...ZH_TW_POTATO_COMPUTER,
  ...ZH_TW_POTATO_MORE,
  ...ZH_TW_POTATO_TEMPLATES,
  ...ZH_TW_POTATO_WELCOME,
  ...ZH_TW_POTATO_WORKFLOWS,
  ...ZH_TW_POTATO_SANDBOX,
  ...ZH_TW_PHONE_DISCORD,
  ...ZH_TW_POTATO_NOTES,
  // Settings window
  Settings: '設定',
  Search: '搜尋',
  'Search settings': '搜尋設定',
  'Settings sections': '設定分類',
  'Search results': '搜尋結果',
  'Coming later': '即將推出',
  // Theme picker (Settings > Appearance)
  Appearance: '外觀',
  Theme: '主題',
  'Pick how the app looks. It changes at once and is remembered.': '選擇 App 的配色。立即生效，並會記住你的選擇。',
  Default: '預設',
  Light: '淺色',
  Pastel: '柔彩',
  Ocean: '海洋',
  Neon: '霓虹',
  Sunset: '夕陽',
  Forest: '森林',
  'Not built yet. None of these do anything today.': '尚未完成，目前都還不能使用。',
  'Not available yet': '尚未提供',
  'Loading settings': '正在載入設定',
  'Close settings': '關閉設定',
  Back: '返回',
  Saved: '已儲存',
  Copy: '複製',
  Language: '語言',
  'Follow the system': '跟隨系統',
  'Potato Bot': 'Potato Bot',
  'Helpers, their brains, agents and their computer.': '小幫手、它們的大腦、代理程式和它們的電腦。',
  Phone: '手機',
  'Use your bots from your phone.': '用手機使用你的機器人。',
  'No settings match “{query}”.': '找不到符合「{query}」的設定。',
};
