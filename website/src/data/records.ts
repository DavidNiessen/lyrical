/**
 * The records on the landing page. The tracks, words and sleeves are made up
 * for this site, so nothing here needs a licence.
 */
export interface Line {
  text: string;
  /** Seconds each word is sung for, one entry per word. */
  beats: number[];
}

export interface Record {
  id: string;
  title: string;
  cover: string;
  /** False when the file has no artwork: colours come from its name instead. */
  artwork: boolean;
  /** Colour of the words, picked to sit well on the sleeve's colours. */
  tint: string;
  lines: Line[];
  /** Another part of the song, for when the record comes back later. */
  verse?: Line[];
}

const sung = (text: string, ...beats: number[]): Line => ({ text, beats });

export const lateKiosk: Record = {
  id: 'late-kiosk',
  title: 'Late Kiosk (Dock 9 Bootleg)',
  cover: 'covers/late-kiosk.webp',
  artwork: true,
  tint: '#ffe3c8',
  lines: [
    sung('Give the crowd the words', 0.42, 0.24, 0.62, 0.26, 1.15),
    sung('Let the whole room sing them back to you', 0.28, 0.2, 0.44, 0.7, 0.42, 0.26, 0.5, 0.2, 0.9),
    sung('Even that bootleg from a friend', 0.5, 0.26, 0.82, 0.3, 0.16, 0.9),
    sung('The one with no lyrics anywhere', 0.2, 0.46, 0.26, 0.5, 0.66, 1.1),
    sung('Colours running down off the cover', 0.62, 0.56, 0.4, 0.3, 0.2, 0.9),
    sung('And they turn when you bring in the next one', 0.22, 0.24, 0.6, 0.24, 0.24, 0.4, 0.2, 0.2, 0.46, 0.8),
  ],
  verse: [
    sung('Coffee at the kiosk, quarter to five', 0.6, 0.18, 0.18, 0.8, 0.5, 0.2, 0.9),
    sung('Taxi lights are washing up the road', 0.5, 0.5, 0.2, 0.6, 0.24, 0.18, 0.9),
    sung('One more song and then we all go home', 0.36, 0.36, 0.7, 0.2, 0.3, 0.24, 0.4, 0.3, 1),
  ],
};

export const saltFlats: Record = {
  id: 'salt-flats',
  title: 'Salt Flats (Extended)',
  cover: 'covers/salt-flats.webp',
  artwork: true,
  tint: '#f3f0c4',
  lines: [
    sung('Drive until the radio goes quiet', 0.7, 0.34, 0.18, 0.74, 0.4, 0.9),
    sung('Salt on the windows, sun on the dash', 0.6, 0.2, 0.18, 0.7, 0.6, 0.2, 0.18, 0.9),
    sung('Nobody out here knows our names', 0.66, 0.3, 0.4, 0.46, 0.3, 1),
  ],
};

export const callMeBack: Record = {
  id: 'call-me-back-ines',
  title: 'Call Me Back, Ines (VIP Mix)',
  cover: 'covers/call-me-back-ines.webp',
  artwork: true,
  tint: '#ffdfe2',
  lines: [
    sung('I kept your number on my hand', 0.24, 0.5, 0.28, 0.66, 0.22, 0.22, 0.9),
    sung('Call me back when the lights come on', 0.5, 0.24, 0.6, 0.24, 0.18, 0.54, 0.36, 0.8),
    sung('Ines, the night is not that long', 0.9, 0.2, 0.5, 0.2, 0.36, 0.32, 0.9),
  ],
};

export const whiteLabel: Record = {
  id: 'white-label',
  title: 'final_master_v7.wav',
  cover: 'covers/white-label.webp',
  artwork: false,
  tint: '#e4e6ff',
  lines: [],
};

export const records = [lateKiosk, saltFlats, callMeBack, whiteLabel];
