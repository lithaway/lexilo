import type { JSX } from "solid-js";

export function EmptyState(props: {
  icon?: JSX.Element;
  title: string;
  desc?: string;
  actionLabel?: string;
  onAction?: () => void;
}) {
  return (
    <div class="lg-empty">
      {props.icon ? <div class="lg-empty__icon">{props.icon}</div> : null}
      <p class="lg-empty__title">{props.title}</p>
      {props.desc ? <p class="lg-empty__desc">{props.desc}</p> : null}
      {props.actionLabel && props.onAction ? (
        <button type="button" class="lg-btn lg-btn--glass lg-empty__action" onClick={props.onAction}>
          {props.actionLabel}
        </button>
      ) : null}
    </div>
  );
}
