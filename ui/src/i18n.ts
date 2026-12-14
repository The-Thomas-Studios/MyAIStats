import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import de from "./locales/de.json";
import en from "./locales/en.json";
import es from "./locales/es.json";
import ru from "./locales/ru.json";

export const LANGUAGES = ["ru", "en", "de", "es"] as const;
export type Language = (typeof LANGUAGES)[number];

/** Native names for the language picker; not translated on purpose. */
export const LANGUAGE_NAMES: Record<Language, string> = { ru: "Русский", en: "English", de: "Deutsch", es: "Español" };

const isLanguage = (l: string): l is Language => (LANGUAGES as readonly string[]).includes(l);

/** UI language from the OS locale, falling back to English. */
export function systemLanguage(): Language {
  const l = (typeof navigator !== "undefined" ? navigator.language : "en").toLowerCase().slice(0, 2);
  return isLanguage(l) ? l : "en";
}

export function applyLanguage(setting: string) {
  const lang = isLanguage(setting) ? setting : systemLanguage();
  if (i18n.language !== lang) void i18n.changeLanguage(lang);
  document.documentElement.lang = lang;
}

/** BCP 47 locale used for numbers and dates in the current language. */
export function intlLocale(): string {
  return { ru: "ru-RU", en: "en-US", de: "de-DE", es: "es-ES" }[isLanguage(i18n.language) ? i18n.language : "en"];
}

void i18n.use(initReactI18next).init({
  resources: { en: { translation: en }, ru: { translation: ru }, de: { translation: de }, es: { translation: es } },
  lng: systemLanguage(),
  fallbackLng: "en",
  interpolation: { escapeValue: false },
});

export default i18n;
