// Names and technical strings that stay as they are in zh-TW, for the coverage sweep (zh-TW.coverage.test.ts).
const ALLOWED: RegExp[] = [
  /(Potato( Bot)?|Cloudflare|Discord|Worker|Claude|ChatGPT|Codex( CLI)?|Windows|WSL|OpenCode( Go| \(API\))?|DeepSeek|GitHub|Notion|Vercel|Chrome|PowerShell)/,
  /English|Token|Companion/, // the Language choice, the word Token, and the fake companion's name
  /https?:\/\/.*/, // addresses
  /[\d.: %$]+/,
  /[a-z0-9.\-/* \n]+/, // a model id, a cron line, a placeholder: no capital first letter
  /[A-Z][A-Za-z]*( [A-Z]?[A-Za-z0-9.]+)* ?[A-Z]?\d[\w. ]*/, // a model name such as "Kimi K3.1 Pro", "OpenJDK 21."
  /[A-Z_]{4,}: .*/, // a back-end error code the fake transports throw; the real ones are mapped to sentences elsewhere
  /(GLM|Kimi|LongCat|MiMo|MiniMax|Step|Linux Mint|Ubuntu|Debian|Fedora|Kali)[\w. -]*/, // model and distro names
  /Ctrl\+.*/,
  /pms1:…/, // the start of an invite link: the code the other computer needs, not a sentence
  /Desktop shell required: .*/, // developer-only error
];
export const COVERAGE_ALLOW = { test: (s: string) => ALLOWED.some((r) => new RegExp(`^(?:${r.source})$`).test(s)) };
// Folders the sweep skips for now (listed in the run report as what remains).
export const COVERAGE_PENDING_DIRS: string[] = [
  'components/chat/', 'components/acp/', 'lib/acpChat.ts', 'lib/acpAddon.ts', // the classic terminal chat
  'components/TerminalViewport.tsx', 'TerminalApp.tsx', 'terminal/', 'hooks/useQuestions.ts', 'hooks/usePaneOutbox.ts', 'hooks/useCockpit.ts', 'lib/paneOutbox.ts', 'lib/questions.ts', 'lib/agentRegistry.ts', // the classic terminal cockpit and the phone terminal window
  'components/cockpit/ApprovalPrompt.tsx', 'components/cockpit/PaneApprovalCard.tsx', 'components/cockpit/QuestionCard.tsx', 'components/cockpit/model.ts', 'lib/approval-risk.ts', 'components/cockpit/companion/', 'lib/companion.ts', // terminal pane cards and the old companion setup
  'phone/', 'dev/', 'lib/tauri.ts', 'lib/dev-labs.ts', // browser preview and developer-only text
  'lib/potato-agent-choice.ts', 'lib/potato-portable.ts', 'lib/potato-templates.ts', // the last one is only a fake preview in English; its real strings go through t() in the sheets
   // instructions written for an agent, not for a person
];
