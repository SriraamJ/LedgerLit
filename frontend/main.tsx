import { createRoot } from "react-dom/client"
import { IconContext } from "@phosphor-icons/react"
import "@fontsource-variable/instrument-sans"
import "@fontsource-variable/bricolage-grotesque"
import "./styles.css"
import { App } from "./app"
import { OnlineDemo } from "./online-demo"

const online = import.meta.env.VITE_LEDGERLIT_ONLINE_DEMO_URL
const ownerWeb = import.meta.env.VITE_LEDGERLIT_OWNER_WEB === "1"
const ownerWebBase = new URL(".", window.location.href).href.replace(/\/$/, "")

createRoot(document.getElementById("root")!).render(
  <IconContext.Provider value={{ "aria-hidden": true }}>
    {ownerWeb ? <OnlineDemo ownerWorkspace origin={ownerWebBase} /> :
      online ? <OnlineDemo origin={online === "same-origin" ? window.location.origin : online} /> : <App />}
  </IconContext.Provider>,
)
