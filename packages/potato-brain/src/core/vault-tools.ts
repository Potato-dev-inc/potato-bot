import { CARD_WAIT_TEXT } from "./question-tools.ts";
import type { ExtraTool } from "./loop.ts";
import type { SandboxReply } from "./sandbox-tools.ts";
import { escapePromptData } from "../lifted/prompt-data.ts";

/**
 * The owner's Vault, from the bot's side. Neither tool can carry or return a secret.
 *
 * `request_payment_fill {site, amount}`: the page in front is a payment form. A card asks the owner to pick one of their saved
 * cards; the app fills the card boxes of that page, submits it and clears them, and the bot only learns "filled" or "declined".
 * Every use is one click by the owner. The amount is the bot's own words, shown as its claim.
 *
 * `request_identity {identity, why}`: the owner's saved name, email, phone and address. The owner allows a bot once per identity;
 * after that the details come back as text. Passwords, card numbers and codes are never part of an identity.
 *
 * Both: `gate: "owner_person"`, off in rooms (loop.ts), and the app checks the same again.
 */
export const REQUEST_PAYMENT_NAME = "request_payment_fill";
/**
 * Hard switch, in step with `VAULT_PAYMENTS_ENABLED` in the app (potato/vault.rs): while false the bot is not offered
 * request_payment_fill and is not told about it, and the app refuses the call anyway. Paying with a saved card waits for the safer
 * bot computer (the bot's shell and Chrome as different users).
 */
export const VAULT_PAYMENTS_OFFERED = false;
export const REQUEST_IDENTITY_NAME = "request_identity";
const SITE_MAX = 100;
const AMOUNT_MAX = 40;
const TEXT_MAX = 300;

const PLAIN_SITE = /^(?:https:\/\/)?[a-z0-9]([a-z0-9.-]*[a-z0-9])?(?::\d{1,5})?(?:\/[A-Za-z0-9._~\/-]*)?$/i;

type Call = (tool: typeof REQUEST_PAYMENT_NAME | typeof REQUEST_IDENTITY_NAME, args: Record<string, unknown>) => Promise<SandboxReply>;

async function ask(call: Call, name: typeof REQUEST_PAYMENT_NAME | typeof REQUEST_IDENTITY_NAME, args: Record<string, unknown>) {
  let reply: SandboxReply;
  try {
    reply = await call(name, args);
  } catch {
    reply = { ok: false, error: { code: "VAULT_FAILED", message: "The app did not answer." } };
  }
  if (!reply.ok) return { text: `${name} did not run [${reply.error.code}]: ${reply.error.message}`, isError: true };
  if ((reply.result as { card?: unknown } | undefined)?.card === true) return { text: CARD_WAIT_TEXT, endTurn: true };
  return { text: escapePromptData(JSON.stringify(reply.result)) };
}

export const REQUEST_PAYMENT_SPEC = {
  name: REQUEST_PAYMENT_NAME,
  description:
    "Ask your owner to pay with one of their saved cards on the payment page in front of you (for example shop.example.com, amount $12.50). " +
    "The app shows a card with the site, the amount you gave, and a choice of their saved cards; if they press Fill and pay, the app fills the card boxes, submits the form and clears the boxes. " +
    "You never see the card number or the code, and you never type them. Your turn ends; their answer (filled or declined) comes as your next message. " +
    "Open the payment page with browser_navigate first: the app only fills the page in front, and only if it is the site you named. " +
    "Say the amount exactly as the page shows it. Only say the payment went through if the page says so. " +
    "Never put a card number, code or name in an argument: this tool takes the site and the amount only, and anything else is refused.",
  parameters: {
    type: "object",
    properties: {
      site: { type: "string", description: `The shop's site, for example shop.example.com (${SITE_MAX} characters at most)` },
      amount: { type: "string", description: `The amount as the page shows it, for example $12.50 (${AMOUNT_MAX} characters at most)` },
    },
    required: ["site", "amount"],
    additionalProperties: false,
  },
};

export function requestPaymentFillTool(opts: { call: Call }): ExtraTool {
  return {
    spec: { ...REQUEST_PAYMENT_SPEC },
    gate: "owner_person",
    async run(args) {
      if (Object.keys(args).some((key) => key !== "site" && key !== "amount")) {
        return { text: `${REQUEST_PAYMENT_NAME} takes only the site and the amount. Never put a card number, code or name in it: the app fills the owner's saved card and you never see it. Nothing was asked.`, isError: true };
      }
      const site = typeof args["site"] === "string" ? args["site"].trim() : "";
      const amount = typeof args["amount"] === "string" ? args["amount"].trim() : "";
      if (site === "" || site.length > SITE_MAX || !PLAIN_SITE.test(site)) {
        return { text: "Say which site, as a plain address like shop.example.com, with no user name, password or question mark in it. Nothing was asked.", isError: true };
      }
      if (amount === "" || amount.length > AMOUNT_MAX || !/\d/.test(amount)) {
        return { text: "Say the amount as the page shows it, for example $12.50. Nothing was asked.", isError: true };
      }
      return ask(opts.call, REQUEST_PAYMENT_NAME, { site, amount });
    },
  };
}

export const REQUEST_IDENTITY_SPEC = {
  name: REQUEST_IDENTITY_NAME,
  description:
    "Ask for your owner's saved identity (their name, email, phone and address) to fill a form. " +
    "The first time for each identity your owner is asked to allow you; after that the details come back here as text. " +
    "It never includes a password, card number or code. Name the identity if there is more than one; the answer lists the saved names. " +
    "If a card is made, your turn ends and their answer comes as your next message; then call this again. " +
    "Only use the details for what your owner asked, and say why you need them.",
  parameters: {
    type: "object",
    properties: {
      identity: { type: "string", description: "The saved identity's name, for example Home (optional when there is only one)" },
      why: { type: "string", description: `What you need it for, one sentence (${TEXT_MAX} characters at most)` },
    },
    additionalProperties: false,
  },
};

export function requestIdentityTool(opts: { call: Call }): ExtraTool {
  return {
    spec: { ...REQUEST_IDENTITY_SPEC },
    gate: "owner_person",
    async run(args) {
      if (Object.keys(args).some((key) => key !== "identity" && key !== "why")) {
        return { text: `${REQUEST_IDENTITY_NAME} takes only the identity's name and a short reason. Nothing was asked.`, isError: true };
      }
      const identity = typeof args["identity"] === "string" ? args["identity"].trim().slice(0, 80) : "";
      const why = typeof args["why"] === "string" ? args["why"].trim().slice(0, TEXT_MAX) : "";
      return ask(opts.call, REQUEST_IDENTITY_NAME, { ...(identity !== "" ? { identity } : {}), ...(why !== "" ? { why } : {}) });
    },
  };
}
