import { t } from "../i18n";

const SEARCH_ICON = (
  <svg class="lg-search__icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
    <circle cx="11" cy="11" r="7" />
    <path d="m20 20-3.8-3.8" />
  </svg>
);

const CLEAR_ICON = (
  <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true">
    <path d="M6 6l12 12M18 6L6 18" />
  </svg>
);

const GO_ICON = (
  <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M5 12h13M13 6l6 6-6 6" />
  </svg>
);

const LOADING_ICON = (
  <svg class="spin" viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" aria-hidden="true">
    <path d="M12 3a9 9 0 1 1-9 9" />
  </svg>
);

export function SearchBar(props: {
  value: () => string;
  onInput: (value: string) => void;
  onSubmit: () => void;
  onClear: () => void;
  onKeyDown?: (e: KeyboardEvent) => void;
  onFocus?: () => void;
  disabled: () => boolean;
  placeholder?: () => string;
  loading: () => boolean;
  expanded?: () => boolean;
  activeDescendant?: () => string | undefined;
  inputRef?: (el: HTMLInputElement) => void;
}) {
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        props.onSubmit();
      }}
    >
      <div class="lg-search lg-liquid">
        {SEARCH_ICON}
        <input
          type="search"
          ref={props.inputRef}
          value={props.value()}
          onInput={(e) => props.onInput(e.currentTarget.value)}
          onKeyDown={props.onKeyDown}
          onFocus={props.onFocus}
          placeholder={props.placeholder?.() ?? t().search.placeholder}
          disabled={props.disabled()}
          aria-label={t().search.inputAria}
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={props.expanded?.() ?? false}
          aria-controls="lexilo-suggestions"
          aria-activedescendant={props.activeDescendant?.()}
          autocomplete="off"
          spellcheck={false}
        />
        {props.value() ? (
          <button
            type="button"
            class="lg-search__clear"
            onClick={props.onClear}
            aria-label={t().search.clear}
            title={t().search.clearTitle}
          >
            {CLEAR_ICON}
          </button>
        ) : null}
        <button
          type="submit"
          class="lg-search__go"
          disabled={props.disabled()}
          aria-label={t().search.submit}
          title={t().search.submitTitle}
        >
          {props.loading() ? LOADING_ICON : GO_ICON}
        </button>
      </div>
    </form>
  );
}
