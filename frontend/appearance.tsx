import { useEffect, useLayoutEffect, useState } from "react"
import { flushSync } from "react-dom"
import { DesktopIcon, MoonStarsIcon, SunIcon } from "@phosphor-icons/react"

const appearanceOptions = [
  { value: "light", label: "Light", icon: SunIcon },
  { value: "dark", label: "Dark", icon: MoonStarsIcon },
  { value: "system", label: "System", icon: DesktopIcon },
] as const

type Appearance = typeof appearanceOptions[number]["value"]
export type Theme = Exclude<Appearance, "system">

const storageKey = "ledgerlit.appearance"
const darkScheme = "(prefers-color-scheme: dark)"

function savedAppearance(): Appearance {
  try {
    const saved = localStorage.getItem(storageKey)
    if (saved === "light" || saved === "dark") return saved
  } catch {
    // The preference can still be used for the current session.
  }
  return "system"
}

export function useAppearance() {
  const [preference, setPreference] = useState(savedAppearance)
  const [systemTheme, setSystemTheme] = useState<Theme>(() => matchMedia(darkScheme).matches ? "dark" : "light")
  const theme = preference === "system" ? systemTheme : preference

  useEffect(() => {
    const media = matchMedia(darkScheme)
    const sync = () => setSystemTheme(media.matches ? "dark" : "light")
    media.addEventListener("change", sync)
    sync()
    return () => media.removeEventListener("change", sync)
  }, [])

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = theme
  }, [theme])

  function chooseAppearance(next: Appearance) {
    const nextTheme = next === "system" ? systemTheme : next
    if (nextTheme !== theme && document.startViewTransition && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
      document.startViewTransition(() => flushSync(() => setPreference(next)))
    } else {
      setPreference(next)
    }
    try {
      localStorage.setItem(storageKey, next)
    } catch {
      // In-memory state still applies the selected theme.
    }
  }

  return { preference, theme, chooseAppearance }
}

export function AppearanceSettings({ value, onChange }: { value: Appearance; onChange: (value: Appearance) => void }) {
  return <section className="panel appearance-panel">
    <div className="panel-head">
      <div><h2>Appearance</h2><p>Applies to this copy of LedgerLit</p></div>
      <fieldset className="appearance-options">
        <legend className="sr-only">Color theme</legend>
        {appearanceOptions.map(({ value: option, label, icon: Icon }) => <label key={option}>
          <input className="sr-only" type="radio" name="appearance" value={option} checked={value === option} onChange={() => onChange(option)} />
          <span><Icon aria-hidden="true" />{label}</span>
        </label>)}
      </fieldset>
    </div>
  </section>
}
