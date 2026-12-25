import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./i18n";
import "./styles/fonts.css";
import "./styles/global.css";
import "./styles/studio.css";
import "./styles/titlebar.css";
import "./styles/settings.css";
import "./styles/start.css";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
