import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import en from "./locales/en.json";
import ru from "./locales/ru.json";

export const LANGUAGES = ["en", "ru"] as const;

export function systemLanguage(): "en" | "ru" {
  const l = (typeof navigator !== "undefined" ? navigator.language : "en").toLowerCase();
  return l.startsWith("ru") ? "ru" : "en";
}

export function applyLanguage(setting: string) {
  const lang = setting === "en" || setting === "ru" ? setting : systemLanguage();
  if (i18n.language !== lang) void i18n.changeLanguage(lang);
  document.documentElement.lang = lang;
}

void i18n.use(initReactI18next).init({
  resources: { en: { translation: en }, ru: { translation: ru } },
  lng: systemLanguage(),
  fallbackLng: "en",
  interpolation: { escapeValue: false },
});

export default i18n;
