// SPDX-License-Identifier: LGPL-3.0-only
import { invoke } from "@tauri-apps/api/core";

export { listen } from "@tauri-apps/api/event";
export const call = invoke;

const units = new Intl.NumberFormat("es", { notation: "compact" });
export const compact = (n) => units.format(n);

/** Los errores del backend llegan en minúscula, como frase suelta. */
export function errorText(error) {
  const text = String(error?.message ?? error);
  return text.charAt(0).toUpperCase() + text.slice(1);
}
