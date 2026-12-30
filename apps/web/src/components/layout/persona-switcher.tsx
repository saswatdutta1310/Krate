import { useState } from "react";
import { Users } from "lucide-react";
import { setSessionFromAuthResponse } from "@/api/client";
import { useAuth } from "@/lib/auth-context";
import { useOptionalDemo } from "@/lib/demo-context";
import { cn } from "@/lib/utils";

interface DemoPersona {
  id: "buyer" | "teammate" | "vendor";
  label: string;
  email: string;
  demoRoles: string[];
}

const DEMO_PERSONAS: DemoPersona[] = [
  { id: "buyer", label: "Buyer", email: "maya@example.com", demoRoles: ["host", "buyer"] },
  { id: "teammate", label: "Teammate", email: "alex@example.com", demoRoles: ["buyer_1", "teammate"] },
  { id: "vendor", label: "Vendor", email: "vendor@forgeworks.dev", demoRoles: ["vendor", "buyer_2"] },
];

export function PersonaSwitcher() {
  const { status, user, login } = useAuth();
  const demo = useOptionalDemo();
  const [switchingId, setSwitchingId] = useState<string | null>(null);

  async function handleSelect(persona: DemoPersona) {
    setSwitchingId(persona.id);
    try {
      const demoMatch = demo?.session?.personas?.find((p) =>
        persona.demoRoles.includes(p.role),
      );
      if (demoMatch) {
        setSessionFromAuthResponse({
          access_token: demoMatch.access_token,
          token_type: "Bearer",
          csrf_token: "",
          expires_in_seconds: 7200,
          user: {
            id: demoMatch.user_id,
            email: demoMatch.email,
            display_name: demoMatch.display_name,
            is_vendor: demoMatch.role === "vendor",
          },
        });
        return;
      }

      await login({
        email: persona.email,
        password: "correct-horse-battery-staple",
      });
    } finally {
      setSwitchingId(null);
    }
  }

  return (
    <div
      role="group"
      aria-label="Persona switcher"
      className="flex items-center gap-1 rounded-md border border-border bg-sunken p-0.5"
    >
      <span className="hidden items-center gap-1 px-1.5 font-mono-tabular text-[10px] uppercase tracking-wider text-ink-subtle sm:inline-flex">
        <Users className="size-3" aria-hidden="true" />
        Persona
      </span>
      {DEMO_PERSONAS.map((persona) => {
        const demoMatch = demo?.session?.personas?.find((p) =>
          persona.demoRoles.includes(p.role),
        );
        const activeEmail = demoMatch?.email ?? persona.email;
        const isActive =
          status === "authenticated" &&
          user?.email.toLowerCase() === activeEmail.toLowerCase();
        const isBusy = switchingId === persona.id;

        return (
          <button
            key={persona.id}
            type="button"
            aria-pressed={isActive}
            disabled={switchingId !== null}
            onClick={() => void handleSelect(persona)}
            className={cn(
              "rounded-sm px-2 py-1 font-mono-tabular text-[11px] font-medium transition-colors duration-150 cursor-pointer disabled:opacity-50",
              isActive
                ? "bg-surface text-ink shadow-xs"
                : "text-ink-muted hover:text-ink",
            )}
          >
            {isBusy ? "..." : persona.label}
          </button>
        );
      })}
    </div>
  );
}
