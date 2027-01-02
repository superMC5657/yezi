import { createContext } from 'react';

/** Changes with the catalog and with the account, so nothing read before either of them is shown after it. */
export const Revision = createContext('');
