import { BrowserRouter, Route, Routes } from "react-router-dom";
import { ProtectedRoute } from "@/components/auth/protected-route";
import { AppShell } from "@/components/layout/app-shell";
import { AuthProvider } from "@/lib/auth";
import { DemoProvider } from "@/lib/demo";
import { ThemeProvider } from "@/lib/theme";
import { CatalogPage } from "@/pages/catalog-page";
import { CrateDetailPage } from "@/pages/crate-detail-page";
import { CratesPage } from "@/pages/crates-page";
import { HostPage } from "@/pages/host-page";
import { JoinPage } from "@/pages/join-page";
import { LicensesPage } from "@/pages/licenses-page";
import { LoginPage } from "@/pages/login-page";
import { NotFoundPage } from "@/pages/not-found-page";
import { OrderDetailPage } from "@/pages/order-detail-page";
import { OrdersPage } from "@/pages/orders-page";
import { ProductPage } from "@/pages/product-page";
import { RegisterPage } from "@/pages/register-page";
import { SoloCheckoutPage } from "@/pages/solo-checkout-page";
import { VendorConsolePage } from "@/pages/vendor-console-page";
import { VendorStorefrontPage } from "@/pages/vendor-storefront-page";
import { VerifyLicensePage } from "@/pages/verify-license-page";

export function App() {
  return (
    <ThemeProvider>
      <AuthProvider>
        <DemoProvider>
          <BrowserRouter>
          <Routes>
            <Route element={<AppShell />}>
              <Route index element={<CratesPage />} />
              <Route path="catalog" element={<CatalogPage />} />
              <Route path="products/:productId" element={<ProductPage />} />
              <Route path="vendors/:vendorId" element={<VendorStorefrontPage />} />
              <Route path="join" element={<JoinPage />} />
              <Route path="c/:code" element={<CrateDetailPage />} />
              <Route path="login" element={<LoginPage />} />
              <Route path="register" element={<RegisterPage />} />
              <Route path="verify" element={<VerifyLicensePage />} />
              <Route path="verify/:licenseId" element={<VerifyLicensePage />} />
              <Route element={<ProtectedRoute />}>
                <Route path="checkout/:productId" element={<SoloCheckoutPage />} />
                <Route path="orders" element={<OrdersPage />} />
                <Route path="orders/:orderId" element={<OrderDetailPage />} />
                <Route path="licenses" element={<LicensesPage />} />
                <Route path="host" element={<HostPage />} />
                <Route path="vendor" element={<VendorConsolePage />} />
              </Route>
              <Route path="*" element={<NotFoundPage />} />
            </Route>
          </Routes>
          </BrowserRouter>
        </DemoProvider>
      </AuthProvider>
    </ThemeProvider>
  );
}
