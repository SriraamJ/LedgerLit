import { createRoot } from "react-dom/client"
import { IconContext } from "@phosphor-icons/react"
import "@fontsource-variable/instrument-sans"
import "@fontsource-variable/bricolage-grotesque"
import "./styles.css"
import { App } from "./app"
import { OnlineDemo } from "./online-demo"

const online = import.meta.env.VITE_LEDGERLIT_ONLINE_DEMO_URL

createRoot(document.getElementById("root")!).render(
  <IconContext.Provider value={{ "aria-hidden": true }}>
    {online ? <OnlineDemo origin={online === "same-origin" ? window.location.origin : online} /> : <App />}
  </IconContext.Provider>,
)
