import { Moon, Sun } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useTheme } from "@/lib/theme-context";

export function ThemeToggle() {
  const { resolvedTheme, toggleTheme } = useTheme();
  const isDark = resolvedTheme === "dark";

  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      onClick={toggleTheme}
      aria-label={isDark ? "Switch to light theme" : "Switch to dark theme"}
      aria-pressed={isDark}
      className="gap-1.5 font-mono-tabular text-xs"
    >
      {isDark ? (
        <>
          <Sun className="size-3.5" aria-hidden="true" />
          <span className="hidden sm:inline">LIGHT</span>
        </>
      ) : (
        <>
          <Moon className="size-3.5" aria-hidden="true" />
          <span className="hidden sm:inline">DARK</span>
        </>
      )}
    </Button>
  );
}
