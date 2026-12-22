import { createRoot } from "react-dom/client"
import { IconContext } from "@phosphor-icons/react"
import "@fontsource-variable/instrument-sans"
import "@fontsource-variable/bricolage-grotesque"
import "./styles.css"
import { App } from "./app"

createRoot(document.getElementById("root")!).render(
  <IconContext.Provider value={{ "aria-hidden": true }}>
    <App />
  </IconContext.Provider>,
)
