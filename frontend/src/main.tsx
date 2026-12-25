import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./i18n";
import "./styles/fonts.css";
import "./styles/global.css";
import "./styles/titlebar.css";
import "./styles/parts.css";
import "./styles/home.css";
import "./styles/agent.css";
import "./styles/editor.css";
import "./styles/bible.css";
import "./styles/motion.css";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
