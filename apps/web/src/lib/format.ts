export function formatMinorMoney(minorUnits: number, currency: string): string {
  const code = currency.toUpperCase();
  const isNegative = minorUnits < 0;
  const abs = Math.abs(Math.trunc(minorUnits));
  const major = Math.floor(abs / 100);
  const minor = abs % 100;
  const formattedMajor = major.toLocaleString("en-US");
  const formattedMinor = String(minor).padStart(2, "0");
  const sign = isNegative ? "-" : "";

  if (code === "USD") {
    return `${sign}$${formattedMajor}.${formattedMinor}`;
  }
  if (code === "EUR") {
    return `${sign}€${formattedMajor}.${formattedMinor}`;
  }
  if (code === "GBP") {
    return `${sign}£${formattedMajor}.${formattedMinor}`;
  }
  return `${sign}${code} ${formattedMajor}.${formattedMinor}`;
}

export function formatCountdown(totalSeconds: number): string {
  const clamped = Math.max(0, Math.floor(totalSeconds));
  const hours = Math.floor(clamped / 3600);
  const minutes = Math.floor((clamped % 3600) / 60);
  const seconds = clamped % 60;
  return [hours, minutes, seconds]
    .map((part) => String(part).padStart(2, "0"))
    .join(":");
}
