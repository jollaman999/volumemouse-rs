// Asks GitHub for the latest release.

import GLib from 'gi://GLib';
import Soup from 'gi://Soup?version=3.0';

import {releaseVersion} from './updates.js';

const LATEST = 'https://api.github.com/repos/jollaman999/volumemouse-rs/releases/latest';

export const RELEASES_PAGE = 'https://github.com/jollaman999/volumemouse-rs/releases/latest';

/** A promise of the latest version. `version` is the one that asks. */
export async function latestVersion(version, cancellable) {
    const session = new Soup.Session({timeout: 60, user_agent: `volumemouse-rs/${version}`});
    const message = Soup.Message.new('GET', LATEST);
    message.request_headers.append('Accept', 'application/vnd.github+json');
    const bytes = await new Promise((resolve, reject) => {
        session.send_and_read_async(message, GLib.PRIORITY_DEFAULT, cancellable, (_s, result) => {
            try {
                resolve(session.send_and_read_finish(result));
            } catch (e) {
                reject(e);
            }
        });
    });
    if (message.get_status() !== Soup.Status.OK)
        throw new Error(`GitHub answered ${message.get_status()}`);
    return releaseVersion(new TextDecoder().decode(bytes.toArray()));
}
