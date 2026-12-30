import { useState } from "react";
import { Users } from "lucide-react";
import { useAuth } from "@/lib/auth-context";
import { cn } from "@/lib/utils";

interface DemoPersona {
  id: "buyer" | "teammate" | "vendor";
  label: string;
  email: string;
}

const DEMO_PERSONAS: DemoPersona[] = [
  { id: "buyer", label: "Buyer", email: "maya@example.com" },
  { id: "teammate", label: "Teammate", email: "alex@example.com" },
  { id: "vendor", label: "Vendor", email: "vendor@forgeworks.dev" },
];

export function PersonaSwitcher() {
  const { status, user, login } = useAuth();
  const [switchingId, setSwitchingId] = useState<string | null>(null);

  async function handleSelect(persona: DemoPersona) {
    setSwitchingId(persona.id);
    try {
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
        const isActive =
          status === "authenticated" &&
          user?.email.toLowerCase() === persona.email.toLowerCase();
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
