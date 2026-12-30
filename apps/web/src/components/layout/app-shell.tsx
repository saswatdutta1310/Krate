import { useState } from "react";
import { Activity, LogOut, Menu, X } from "lucide-react";
import { Link, NavLink, Outlet, useNavigate } from "react-router-dom";
import { Button } from "@/components/ui/button";
import { XRayDrawer } from "@/components/xray/xray-drawer";
import { useAuth } from "@/lib/auth-context";
import { cn } from "@/lib/utils";
import { PersonaSwitcher } from "./persona-switcher";
import { ThemeToggle } from "./theme-toggle";

interface NavItem {
  to: string;
  label: string;
  end?: boolean;
}

const NAV_ITEMS: NavItem[] = [
  { to: "/", label: "Crates", end: true },
  { to: "/catalog", label: "Catalog" },
  { to: "/join", label: "Join by code" },
  { to: "/orders", label: "Orders" },
  { to: "/licenses", label: "Licenses" },
  { to: "/vendor", label: "Vendor" },
];

function CrateMark() {
  return (
    <svg
      width="20"
      height="20"
      viewBox="0 0 20 20"
      fill="none"
      aria-hidden="true"
      className="shrink-0"
    >
      <rect
        x="1.5"
        y="1.5"
        width="17"
        height="17"
        rx="2"
        stroke="currentColor"
        strokeWidth="1.5"
      />
      <rect x="4.5" y="4.5" width="4.5" height="4.5" rx="0.5" fill="currentColor" />
      <rect x="11" y="4.5" width="4.5" height="4.5" rx="0.5" fill="var(--accent)" />
      <rect x="4.5" y="11" width="4.5" height="4.5" rx="0.5" fill="currentColor" />
      <rect
        x="11"
        y="11"
        width="4.5"
        height="4.5"
        rx="0.5"
        stroke="currentColor"
        strokeWidth="1.25"
      />
    </svg>
  );
}

export function AppShell() {
  const [mobileMenuOpen, setMobileMenuOpen] = useState(false);
  const [xrayOpen, setXrayOpen] = useState(false);
  const [loggingOut, setLoggingOut] = useState(false);
  const { status, user, logout } = useAuth();
  const navigate = useNavigate();

  async function handleLogout() {
    setLoggingOut(true);
    try {
      await logout();
      setMobileMenuOpen(false);
      void navigate("/login", { replace: true });
    } finally {
      setLoggingOut(false);
    }
  }

  return (
    <div className="flex min-h-dvh flex-col bg-bg text-ink">
      <a
        href="#main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded-md focus:bg-accent focus:px-3 focus:py-2 focus:text-xs focus:font-medium focus:text-accent-ink"
      >
        Skip to content
      </a>

      <header className="border-b border-border bg-surface">
        <div className="mx-auto flex h-14 max-w-6xl items-center justify-between gap-3 px-4 sm:px-6">
          <div className="flex items-center gap-6">
            <Link
              to="/"
              className="flex items-center gap-2.5 text-sm font-semibold tracking-tight text-ink"
            >
              <CrateMark />
              <span>StackCrate</span>
            </Link>

            <nav aria-label="Primary" className="hidden items-center gap-1 md:flex">
              {NAV_ITEMS.map((item) => (
                <NavLink
                  key={item.to}
                  to={item.to}
                  end={item.end}
                  className={({ isActive }) =>
                    cn(
                      "rounded-md px-2.5 py-1.5 text-sm transition-colors duration-150",
                      isActive
                        ? "bg-sunken font-medium text-ink"
                        : "text-ink-muted hover:bg-sunken/60 hover:text-ink",
                    )
                  }
                >
                  {item.label}
                </NavLink>
              ))}
            </nav>
          </div>

          <div className="flex items-center gap-2">
            <PersonaSwitcher />
            <Button
              type="button"
              variant="outline"
              size="sm"
              aria-expanded={xrayOpen}
              onClick={() => setXrayOpen(true)}
            >
              <Activity className="size-3.5" aria-hidden="true" />
              <span>X-Ray</span>
            </Button>
            {status === "authenticated" && user ? (
              <div className="hidden items-center gap-2 md:flex">
                <span className="max-w-36 truncate font-mono-tabular text-xs text-ink-muted">
                  {user.display_name}
                </span>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={loggingOut}
                  onClick={() => {
                    void handleLogout();
                  }}
                >
                  <LogOut className="size-3.5" aria-hidden="true" />
                  <span>{loggingOut ? "Signing out..." : "Sign out"}</span>
                </Button>
              </div>
            ) : status !== "loading" ? (
              <div className="hidden items-center gap-1.5 md:flex">
                <Button asChild variant="ghost" size="sm">
                  <Link to="/login">Sign in</Link>
                </Button>
                <Button asChild size="sm">
                  <Link to="/register">Register</Link>
                </Button>
              </div>
            ) : null}

            <ThemeToggle />

            <Button
              type="button"
              variant="outline"
              size="icon"
              className="md:hidden"
              aria-label={mobileMenuOpen ? "Close navigation menu" : "Open navigation menu"}
              aria-expanded={mobileMenuOpen}
              aria-controls="mobile-nav"
              onClick={() => setMobileMenuOpen((prev) => !prev)}
            >
              {mobileMenuOpen ? (
                <X className="size-4" aria-hidden="true" />
              ) : (
                <Menu className="size-4" aria-hidden="true" />
              )}
            </Button>
          </div>
        </div>

        {mobileMenuOpen && (
          <nav
            id="mobile-nav"
            aria-label="Mobile"
            className="border-t border-border bg-surface px-4 py-2 md:hidden"
          >
            <ul className="flex flex-col gap-1">
              {NAV_ITEMS.map((item) => (
                <li key={item.to}>
                  <NavLink
                    to={item.to}
                    end={item.end}
                    onClick={() => setMobileMenuOpen(false)}
                    className={({ isActive }) =>
                      cn(
                        "block rounded-md px-3 py-2 text-sm transition-colors duration-150",
                        isActive
                          ? "bg-sunken font-medium text-ink"
                          : "text-ink-muted hover:bg-sunken/60 hover:text-ink",
                      )
                    }
                  >
                    {item.label}
                  </NavLink>
                </li>
              ))}
            </ul>

            <div className="mt-2 border-t border-border pt-2">
              {status === "authenticated" && user ? (
                <div className="flex items-center justify-between gap-2 px-3 py-1.5">
                  <span className="truncate font-mono-tabular text-xs text-ink-muted">
                    {user.display_name}
                  </span>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={loggingOut}
                    onClick={() => {
                      void handleLogout();
                    }}
                  >
                    <LogOut className="size-3.5" aria-hidden="true" />
                    <span>{loggingOut ? "Signing out..." : "Sign out"}</span>
                  </Button>
                </div>
              ) : status !== "loading" ? (
                <div className="flex items-center gap-2 px-1">
                  <Button
                    asChild
                    variant="outline"
                    size="sm"
                    className="flex-1"
                    onClick={() => setMobileMenuOpen(false)}
                  >
                    <Link to="/login">Sign in</Link>
                  </Button>
                  <Button
                    asChild
                    size="sm"
                    className="flex-1"
                    onClick={() => setMobileMenuOpen(false)}
                  >
                    <Link to="/register">Register</Link>
                  </Button>
                </div>
              ) : null}
            </div>
          </nav>
        )}
      </header>

      <main
        id="main-content"
        tabIndex={-1}
        className="mx-auto w-full max-w-6xl flex-1 px-4 py-6 sm:px-6"
      >
        <Outlet />
      </main>
      <XRayDrawer open={xrayOpen} onClose={() => setXrayOpen(false)} />

      <footer className="border-t border-border bg-surface">
        <div className="mx-auto flex max-w-6xl flex-col gap-1 px-4 py-3 text-xs text-ink-muted sm:flex-row sm:items-center sm:justify-between sm:px-6">
          <span className="font-mono-tabular">
            STACKCRATE // GROUP SEAT CHECKOUT
          </span>
          <span className="font-mono-tabular text-ink-subtle">
            AUTHORIZE AT MIN · CAPTURE AT FINAL TIER
          </span>
        </div>
      </footer>
    </div>
  );
}
