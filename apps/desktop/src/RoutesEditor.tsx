import { useCallback, useEffect, useState } from "react";
import { type Identity, listIdentities } from "./identities";
import { type Route, addRoute, listRoutes, removeRoute } from "./compose";
import { listAccounts } from "./accounts";
import { Icon } from "./icons";
import { t } from "./i18n";

/**
 * An account's declared routes: mail written to another account's identity
 * arrives in this account's mailbox (a forwarder, say), and is answered and
 * forwarded from that identity without asking. Only what the person declared
 * here (or accepted in the composer) switches the account: header evidence
 * never does, and anything else is offered to the composer instead.
 */
export function RoutesEditor({ accountId }: { accountId: string }) {
  const [routes, setRoutes] = useState<Route[] | null>(null);
  const [others, setOthers] = useState<Identity[] | null>(null);
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const reload = useCallback(() => {
    listRoutes(accountId).then((found) => setRoutes(found.routes), (failure: unknown) => setError(String(failure)));
  }, [accountId]);
  useEffect(reload, [reload]);
  useEffect(() => {
    let current = true;
    listAccounts()
      .then((accounts) => Promise.all(accounts.filter((account) => account.id !== accountId).map((account) => listIdentities(account.id))))
      .then((lists) => current && setOthers(lists.flat()), () => current && setOthers(null));
    return () => {
      current = false;
    };
  }, [accountId]);

  const declare = async (identityId: number) => {
    setError(null);
    try {
      await addRoute(accountId, identityId);
      setAdding(false);
      reload();
    } catch (failure) {
      setError(String(failure));
    }
  };
  const takeBack = async (id: number) => {
    setError(null);
    try {
      await removeRoute(id);
      reload();
    } catch (failure) {
      setError(String(failure));
    }
  };

  if (routes === null) return error ? <p className="error small" role="alert">{error}</p> : null;
  return (
    <div className="account-form">
      <p className="muted small">{t("Mail written to these addresses arrives here (a forwarder, say) and is answered from them without asking.")}</p>
      {error && <p className="error small" role="alert">{error}</p>}
      {routes.map((route) => (
        <div key={route.id} className="form-row">
          <span className="route-address">{route.from.address}</span>
          <button
            type="button"
            className="btn small danger"
            onClick={() => void takeBack(route.id)}
            aria-label={t("Stop answering mail written to {email} from it", { email: route.from.address ?? "" })}
          >
            <Icon name="trash" size={14} />
            {t("Remove")}
          </button>
        </div>
      ))}
      {routes.length === 0 && <p className="muted small">{t("None yet.")}</p>}
      {adding ? (
        others && others.length > 0 ? (
          <div className="form-row">
            <select
              className="input"
              aria-label={t("Which address to answer from")}
              onChange={(event) => void declare(Number(event.target.value))}
              defaultValue=""
            >
              <option value="" disabled>
                {t("Choose an address of another account")}
              </option>
              {others.map((identity) => (
                <option key={identity.id} value={identity.id}>
                  {identity.email}
                </option>
              ))}
            </select>
            <button type="button" className="btn small" onClick={() => setAdding(false)}>
              {t("Cancel")}
            </button>
          </div>
        ) : (
          <p className="muted small">{t("Another account, whose addresses arrive here, would have one.")}</p>
        )
      ) : (
        <div>
          <button type="button" className="btn small" onClick={() => setAdding(true)}>
            <Icon name="plus" size={15} />
            {t("Declare mail that arrives here")}
          </button>
        </div>
      )}
    </div>
  );
}
