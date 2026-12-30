import { createContext, useContext } from "react";
import type { components } from "@/api/schema";

export type DemoSessionResponse = components["schemas"]["DemoSessionResponse"];

export interface DemoContextValue {
  session: DemoSessionResponse | null;
  starting: boolean;
  resetting: boolean;
  error: string | null;
  startDemo: () => Promise<DemoSessionResponse | null>;
  resetDemo: () => Promise<DemoSessionResponse | null>;
  clearDemo: () => void;
}

export const DemoContext = createContext<DemoContextValue | null>(null);

export function useOptionalDemo(): DemoContextValue | null {
  return useContext(DemoContext);
}

export function useDemo(): DemoContextValue {
  const ctx = useContext(DemoContext);
  if (!ctx) {
    throw new Error("useDemo must be used within a DemoProvider");
  }
  return ctx;
}
