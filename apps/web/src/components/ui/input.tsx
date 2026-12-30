import { forwardRef, type InputHTMLAttributes } from "react";
import { cn } from "@/lib/utils";

export type InputProps = InputHTMLAttributes<HTMLInputElement>;

export const Input = forwardRef<HTMLInputElement, InputProps>(function Input(
  { className, type = "text", ...props },
  ref,
) {
  return (
    <input
      ref={ref}
      type={type}
      className={cn(
        "flex h-9 w-full rounded-md border border-border-strong bg-sunken px-3 py-1.5 text-sm text-ink placeholder:text-ink-subtle transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-50 aria-[invalid=true]:border-status-danger",
        className,
      )}
      {...props}
    />
  );
});
