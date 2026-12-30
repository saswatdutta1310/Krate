import { useState, type FormEvent } from "react";
import { useNavigate } from "react-router-dom";
import { Button } from "@/components/ui/button";

export function JoinPage() {
  const [code, setCode] = useState("");
  const navigate = useNavigate();

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const cleaned = code.trim().toUpperCase();
    if (cleaned.length > 0) {
      void navigate(`/c/${cleaned}`);
    }
  }

  return (
    <div className="mx-auto max-w-md space-y-6">
      <div className="border-b border-border pb-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          CROCKFORD BASE32 ENTRY
        </p>
        <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
          Join crate by code
        </h1>
      </div>

      <form
        onSubmit={handleSubmit}
        className="space-y-4 rounded-lg border border-border bg-surface p-4"
      >
        <div className="space-y-1.5">
          <label
            htmlFor="crate-code"
            className="block font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
          >
            6-character crate code
          </label>
          <input
            id="crate-code"
            name="code"
            type="text"
            inputMode="text"
            autoComplete="off"
            maxLength={6}
            value={code}
            onChange={(e) => setCode(e.target.value.toUpperCase())}
            placeholder="K7M9P2"
            className="w-full rounded-md border border-border-strong bg-sunken px-3 py-2 font-mono-tabular text-base tracking-widest text-ink placeholder:text-ink-subtle"
          />
        </div>
        <Button type="submit" className="w-full" disabled={code.trim().length === 0}>
          Preview crate
        </Button>
      </form>
    </div>
  );
}
