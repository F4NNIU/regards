import { Component, type ErrorInfo, type ReactNode } from "react";
import { t } from "./i18n";

/**
 * What shows in place of a part of the window that failed to draw. Without
 * it, one such error empties the whole window. Nothing is lost by it: mail
 * and drafts are with the daemon.
 */
export class Crash extends Component<{ children: ReactNode; title: string }, { problem: string | null }> {
  state = { problem: null as string | null };

  static getDerivedStateFromError(error: unknown) {
    return { problem: String(error) };
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error(error, info.componentStack);
  }

  render() {
    if (this.state.problem === null) return this.props.children;
    return (
      <div className="empty" role="alert">
        <h2>{this.props.title}</h2>
        <p>{t("Your mail and your drafts are safe. If it happens again, please report it, with this text:")}</p>
        <p className="muted small">{this.state.problem}</p>
        <button type="button" className="btn" onClick={() => this.setState({ problem: null })}>
          {t("Try again")}
        </button>
      </div>
    );
  }
}
