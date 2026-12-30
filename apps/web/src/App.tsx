import { BrowserRouter, Route, Routes } from "react-router-dom";
import { AppShell } from "@/components/layout/app-shell";
import { ThemeProvider } from "@/lib/theme";
import { CrateDetailPage } from "@/pages/crate-detail-page";
import { CratesPage } from "@/pages/crates-page";
import { HostPage } from "@/pages/host-page";
import { JoinPage } from "@/pages/join-page";
import { NotFoundPage } from "@/pages/not-found-page";
import { OrdersPage } from "@/pages/orders-page";

export function App() {
  return (
    <ThemeProvider>
      <BrowserRouter>
        <Routes>
          <Route element={<AppShell />}>
            <Route index element={<CratesPage />} />
            <Route path="join" element={<JoinPage />} />
            <Route path="c/:code" element={<CrateDetailPage />} />
            <Route path="orders" element={<OrdersPage />} />
            <Route path="host" element={<HostPage />} />
            <Route path="*" element={<NotFoundPage />} />
          </Route>
        </Routes>
      </BrowserRouter>
    </ThemeProvider>
  );
}
