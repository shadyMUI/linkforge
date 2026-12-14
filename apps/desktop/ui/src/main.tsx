import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import Card from "./Card";
import "./styles.css";

// The shell opens the card beside the clock with its own hash.
const page = window.location.hash;

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {page.startsWith("#card") ? <Card first={page === "#card-first"} /> : <App />}
  </React.StrictMode>,
);
