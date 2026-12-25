import React, { createContext, useContext, useEffect } from "react";
import { de, type Translations } from "./de";
import { en } from "./en";

export type Language = "de" | "en";

interface I18nContextValue {
  lang: Language;
  t: Translations;
}

const I18nContext = createContext<I18nContextValue>({ lang: "de", t: de });

export function I18nProvider({
  lang,
  children,
}: {
  lang: Language;
  children: React.ReactNode;
}) {
  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  const value: I18nContextValue = {
    lang,
    t: lang === "en" ? en : de,
  };

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n() {
  return useContext(I18nContext);
}
