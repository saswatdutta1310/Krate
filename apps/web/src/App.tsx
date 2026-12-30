import { ThemeProvider } from "@/lib/theme";

export function App() {
  return (
    <ThemeProvider>
      <main className="min-h-dvh bg-bg text-ink p-6">
        <h1 className="text-xl font-semibold tracking-tight">StackCrate</h1>
      </main>
    </ThemeProvider>
  );
}
