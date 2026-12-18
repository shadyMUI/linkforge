// In-app guide for turning on Pro Mode from the phone and the PC.

import { t } from "./i18n";
import { SectionHead } from "./parts";
import type { SectionProps } from "./App";

const WINDOWS_COMMAND = `adb kill-server
& "$env:LOCALAPPDATA\\LinkForge\\linkforge-daemon.exe" enable-pro --dex .\\linkforge-shell.dex`;

const SOURCE_COMMAND =
  ".\\target\\release\\linkforge-daemon.exe enable-pro --dex .\\android-shell-server\\build\\dex\\linkforge-shell.dex";

export function ProSection(_: SectionProps) {
  return (
    <section className="section narrow guide">
      <SectionHead title={t.proGuideTitle} />
      <p className="lead">{t.proIntro}</p>

      <div className="card guide-card">
        <h2>
          <span className="guide-num" aria-hidden="true">1</span>
          {t.proShizukuTitle}
        </h2>
        <p className="note">{t.proShizukuSub}</p>
        <ol className="guide-steps">
          {t.proShizukuSteps.map((step) => (
            <li key={step}>{step}</li>
          ))}
        </ol>
        <p className="note guide-tip">{t.proShizukuTip}</p>
      </div>

      <div className="card guide-card">
        <h2>
          <span className="guide-num" aria-hidden="true">2</span>
          {t.proPhoneTitle}
        </h2>
        <p className="note">{t.proPhoneSub}</p>
        <ol className="guide-steps">
          {t.proPhoneSteps.map((step) => (
            <li key={step}>{step}</li>
          ))}
        </ol>
        <p className="note guide-tip">{t.proPhoneTip}</p>
      </div>

      <div className="card guide-card">
        <h2>
          <span className="guide-num" aria-hidden="true">3</span>
          {t.proPcTitle}
        </h2>
        <p className="note">{t.proPcSub}</p>
        <ol className="guide-steps">
          {t.proPcSteps.map((step) => (
            <li key={step}>{step}</li>
          ))}
        </ol>
        <pre className="guide-code">
          <code>{WINDOWS_COMMAND}</code>
        </pre>
        <p className="note guide-tip">{t.proPcSource}</p>
        <pre className="guide-code">
          <code>{SOURCE_COMMAND}</code>
        </pre>
      </div>

      <div className="card guide-card">
        <h2>{t.proCheckTitle}</h2>
        <ul className="guide-checks">
          {t.proChecks.map((item) => (
            <li key={item}>{item}</li>
          ))}
        </ul>
      </div>

      <div className="card guide-card">
        <h2>{t.proFaqTitle}</h2>
        {t.proFaq.map((item) => (
          <details key={item.q} className="guide-faq">
            <summary>{item.q}</summary>
            <p>{item.a}</p>
          </details>
        ))}
      </div>
    </section>
  );
}
