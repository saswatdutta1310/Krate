import type { components } from "@/api/schema";

export type PaymentState = components["schemas"]["PaymentState"];

export interface PaymentStatePresentation {
  label: string;
  badgeVariant: "ok" | "warn" | "danger" | "neutral" | "accent";
  headline: string;
  description: string;
  isTerminal: boolean;
  isPendingOrUnknown: boolean;
}

export function describePaymentState(
  state: PaymentState,
): PaymentStatePresentation {
  switch (state) {
    case "CAPTURED":
      return {
        label: "CAPTURED",
        badgeVariant: "ok",
        headline: "Payment captured",
        description:
          "Final settlement is complete. Your individual license key is issued in My licenses.",
        isTerminal: true,
        isPendingOrUnknown: false,
      };
    case "AUTHORIZED":
      return {
        label: "AUTHORIZED",
        badgeVariant: "accent",
        headline: "Authorization held",
        description:
          "Your seat hold is authorized. Funds are not captured until the crate locks.",
        isTerminal: false,
        isPendingOrUnknown: true,
      };
    case "AUTHORIZING":
      return {
        label: "AUTHORIZING",
        badgeVariant: "warn",
        headline: "Authorizing payment",
        description:
          "Waiting for payment provider confirmation. Do not submit a duplicate charge.",
        isTerminal: false,
        isPendingOrUnknown: true,
      };
    case "CAPTURING":
      return {
        label: "CAPTURING",
        badgeVariant: "warn",
        headline: "Capturing payment",
        description:
          "Final tier capture is in progress with the payment provider.",
        isTerminal: false,
        isPendingOrUnknown: true,
      };
    case "UNKNOWN":
      return {
        label: "UNKNOWN",
        badgeVariant: "warn",
        headline: "Outcome unknown — reconciling",
        description:
          "The payment provider timed out. StackCrate is reconciling this payment; do not assume failure or recharge.",
        isTerminal: false,
        isPendingOrUnknown: true,
      };
    case "VOIDING":
      return {
        label: "VOIDING",
        badgeVariant: "neutral",
        headline: "Releasing authorization",
        description: "The authorization hold is being voided.",
        isTerminal: false,
        isPendingOrUnknown: true,
      };
    case "VOIDED":
      return {
        label: "VOIDED",
        badgeVariant: "neutral",
        headline: "Authorization voided",
        description: "The hold was released and no funds were captured.",
        isTerminal: true,
        isPendingOrUnknown: false,
      };
    case "REFUNDING":
      return {
        label: "REFUNDING",
        badgeVariant: "warn",
        headline: "Refunding payment",
        description: "A refund is in progress.",
        isTerminal: false,
        isPendingOrUnknown: true,
      };
    case "REFUNDED":
      return {
        label: "REFUNDED",
        badgeVariant: "neutral",
        headline: "Payment refunded",
        description: "Captured funds have been refunded.",
        isTerminal: true,
        isPendingOrUnknown: false,
      };
    case "FAILED":
      return {
        label: "FAILED",
        badgeVariant: "danger",
        headline: "Payment failed",
        description: "The payment could not be completed.",
        isTerminal: true,
        isPendingOrUnknown: false,
      };
  }
}

export function maskLicenseKey(keyValue: string): string {
  const parts = keyValue.split("-");
  if (parts.length >= 3) {
    return parts
      .map((part, idx) =>
        idx === 0 || idx === parts.length - 1
          ? part
          : "•".repeat(Math.max(4, part.length)),
      )
      .join("-");
  }
  if (keyValue.length <= 6) {
    return "•".repeat(keyValue.length);
  }
  return `${keyValue.slice(0, 3)}${"•".repeat(keyValue.length - 6)}${keyValue.slice(-3)}`;
}
