import * as React from "react";
import { Navigate, Route, Routes } from "react-router-dom";
import { BarChart3, Boxes, Building2, ClipboardList, CreditCard, FileText, LayoutDashboard, Package, Receipt, Settings as Cog, ShieldCheck, ShoppingBag, ShoppingCart, Store, Tags, Truck, Users, Warehouse, Wallet, BadgeDollarSign, Archive, Undo2, Banknote } from "lucide-react";
import { AppShell, RequireRole } from "@/layouts/AppShell";
import Landing from "@/pages/Landing";
import { Login, Register, Security } from "@/pages/Auth";
import { AuditPage, Notifications } from "@/pages/Shared";
import Dashboard from "@/pages/merchant/Dashboard";
import { NewOrder, OrderDetail, OrdersList } from "@/pages/merchant/Orders";
import { Categories, Inventory, ProductDetail, Products, Suppliers } from "@/pages/merchant/Catalog";
import { PaymentsPage, PurchaseOrderDetail, PurchaseOrders, RefundsReturns, Shipments } from "@/pages/merchant/Purchasing";
import { Pos } from "@/pages/merchant/Pos";
import Wms from "@/pages/merchant/Wms";
import Crm from "@/pages/merchant/Crm";
import Accounting from "@/pages/merchant/Accounting";
import Reports from "@/pages/merchant/Reports";
import Settings from "@/pages/merchant/Settings";
import Staff from "@/pages/merchant/Staff";
import { SupplierCatalogue, SupplierDashboard, SupplierInventory, SupplierOrderDetail, SupplierOrders, SupplierPayouts, SupplierProfile, SupplierShipments } from "@/pages/supplier/Supplier";
import { AdminDashboard, AdminSettings, AdminSuppliers, Marketplace, Merchants, PlatformReport, Subscriptions, Transactions } from "@/pages/admin/Admin";
import { CartPage, CheckoutPage, PayPage, ProductPage, StoreHome, StoreLayout } from "@/pages/store/Store";
import { AccountLayout, Addresses, MyOrder, MyOrders, Profile, Support } from "@/pages/store/Account";
import type { NavSection } from "@/layouts/AppShell";

const merchantNav: NavSection[] = [
  { items: [{ to: "/app", label: "Dashboard", icon: LayoutDashboard, end: true }] },
  { title: "Sales", items: [{ to: "/app/orders", label: "Orders", icon: ShoppingBag, perm: "orders.view" }, { to: "/app/payments", label: "Payments", icon: CreditCard, perm: "payments.view" }, { to: "/app/refunds", label: "Refunds & returns", icon: Undo2, perm: "refunds.view" }, { to: "/app/pos", label: "Point of sale", icon: Receipt, perm: "pos.view" }] },
  { title: "Catalogue", items: [{ to: "/app/products", label: "Products", icon: Package, perm: "products.view" }, { to: "/app/categories", label: "Categories", icon: Tags, perm: "products.view" }, { to: "/app/inventory", label: "Product & stock", icon: Boxes, perm: "inventory.view" }, { to: "/app/suppliers", label: "Suppliers", icon: Building2, perm: "suppliers.view" }] },
  { title: "Fulfilment", items: [{ to: "/app/purchasing", label: "Purchasing", icon: ClipboardList, perm: "purchasing.view" }, { to: "/app/shipments", label: "Shipments", icon: Truck, perm: "shipments.view" }, { to: "/app/warehouse", label: "Warehouse", icon: Warehouse, perm: "warehouse.view" }] },
  { title: "Business", items: [{ to: "/app/crm", label: "Customers & CRM", icon: Users, perm: "customers.view" }, { to: "/app/accounting", label: "Accounting", icon: Wallet, perm: "accounting.view" }, { to: "/app/reports", label: "Reports", icon: BarChart3, perm: "reports.view" }, { to: "/app/staff", label: "Staff & roles", icon: ShieldCheck, perm: "staff.view" }, { to: "/app/settings", label: "Settings", icon: Cog, perm: "settings.view" }, { to: "/app/audit", label: "Audit trail", icon: FileText, perm: "audit.view" }] },
];
const supplierNav: NavSection[] = [{ items: [
  { to: "/supplier", label: "Dashboard", icon: LayoutDashboard, end: true }, { to: "/supplier/purchase-orders", label: "Purchase orders", icon: ClipboardList }, { to: "/supplier/shipments", label: "Shipments", icon: Truck },
  { to: "/supplier/catalogue", label: "Product catalogue", icon: Package }, { to: "/supplier/inventory", label: "Inventory", icon: Archive }, { to: "/supplier/payouts", label: "Payouts", icon: Banknote }, { to: "/supplier/profile", label: "Profile", icon: Building2 },
] }];
const adminNav: NavSection[] = [{ items: [
  { to: "/admin", label: "Overview", icon: LayoutDashboard, end: true }, { to: "/admin/merchants", label: "Merchants", icon: Store }, { to: "/admin/suppliers", label: "Suppliers", icon: Building2 }, { to: "/admin/subscriptions", label: "Subscriptions", icon: BadgeDollarSign },
  { to: "/admin/marketplace", label: "Marketplace", icon: ShoppingCart }, { to: "/admin/transactions", label: "Transactions", icon: CreditCard }, { to: "/admin/reports", label: "Reports", icon: BarChart3 }, { to: "/admin/audit", label: "Audit trail", icon: FileText }, { to: "/admin/settings", label: "Platform settings", icon: Cog },
] }];

export default function App() {
  return (
    <Routes>
      <Route path="/" element={<Landing />} />
      <Route path="/login" element={<Login />} />
      <Route path="/register" element={<Register />} />
      <Route path="/security" element={<Security />} />
      <Route path="/s/:slug" element={<StoreLayout />}>
        <Route index element={<StoreHome />} /><Route path="p/:pslug" element={<ProductPage />} /><Route path="cart" element={<CartPage />} /><Route path="checkout" element={<CheckoutPage />} /><Route path="pay/:orderId" element={<PayPage />} />
      </Route>
      <Route path="/account" element={<RequireRole roles={["customer"]}><AccountLayout /></RequireRole>}>
        <Route index element={<Navigate to="orders" replace />} /><Route path="orders" element={<MyOrders />} /><Route path="orders/:id" element={<MyOrder />} /><Route path="addresses" element={<Addresses />} /><Route path="support" element={<Support />} /><Route path="profile" element={<Profile />} /><Route path="notifications" element={<Notifications />} />
      </Route>
      <Route path="/app" element={<RequireRole roles={["merchant_owner", "staff"]}><AppShell brand="TindaHUB" nav={merchantNav} notifPath="/app/notifications" /></RequireRole>}>
        <Route index element={<Dashboard />} /><Route path="orders" element={<OrdersList />} /><Route path="orders/new" element={<NewOrder />} /><Route path="orders/:id" element={<OrderDetail />} />
        <Route path="payments" element={<PaymentsPage />} /><Route path="refunds" element={<RefundsReturns />} /><Route path="pos" element={<Pos />} />
        <Route path="products" element={<Products />} /><Route path="products/:id" element={<ProductDetail />} /><Route path="categories" element={<Categories />} /><Route path="inventory" element={<Inventory />} /><Route path="suppliers" element={<Suppliers />} />
        <Route path="purchasing" element={<PurchaseOrders />} /><Route path="purchasing/:id" element={<PurchaseOrderDetail />} /><Route path="shipments" element={<Shipments />} /><Route path="warehouse" element={<Wms />} />
        <Route path="crm" element={<Crm />} /><Route path="accounting" element={<Accounting />} /><Route path="reports" element={<Reports />} /><Route path="staff" element={<Staff />} /><Route path="settings" element={<Settings />} />
        <Route path="audit" element={<AuditPage endpoint="/m/audit" />} /><Route path="notifications" element={<Notifications />} />
      </Route>
      <Route path="/supplier" element={<RequireRole roles={["supplier"]}><AppShell brand="TindaHUB Supplier" nav={supplierNav} notifPath="/supplier/notifications" /></RequireRole>}>
        <Route index element={<SupplierDashboard />} /><Route path="purchase-orders" element={<SupplierOrders />} /><Route path="purchase-orders/:id" element={<SupplierOrderDetail />} /><Route path="shipments" element={<SupplierShipments />} /><Route path="catalogue" element={<SupplierCatalogue />} /><Route path="inventory" element={<SupplierInventory />} /><Route path="payouts" element={<SupplierPayouts />} /><Route path="profile" element={<SupplierProfile />} /><Route path="notifications" element={<Notifications />} />
      </Route>
      <Route path="/admin" element={<RequireRole roles={["platform_admin"]}><AppShell brand="TindaHUB Admin" nav={adminNav} notifPath="/admin/notifications" /></RequireRole>}>
        <Route index element={<AdminDashboard />} /><Route path="merchants" element={<Merchants />} /><Route path="suppliers" element={<AdminSuppliers />} /><Route path="subscriptions" element={<Subscriptions />} /><Route path="marketplace" element={<Marketplace />} /><Route path="transactions" element={<Transactions />} /><Route path="reports" element={<PlatformReport />} /><Route path="audit" element={<AuditPage endpoint="/admin/audit" />} /><Route path="settings" element={<AdminSettings />} /><Route path="notifications" element={<Notifications />} />
      </Route>
      <Route path="*" element={<div className="p-10 text-center"><p className="text-lg font-semibold">Page not found</p></div>} />
    </Routes>
  );
}
void React;
