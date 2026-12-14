/** Who a profile is for: a rating limit the server enforces everywhere (PUT /profiles/{id}/rating). */
export interface Audience {
  rating: string | null;
  label: string;
  hint: string;
}

export const AUDIENCES: Audience[] = [
  { rating: null, label: 'Everyone', hint: 'No limit' },
  { rating: 'PG-13', label: 'Older kids', hint: 'PG-13 and under' },
  { rating: 'PG', label: 'Kids', hint: 'PG and under' },
  { rating: 'G', label: 'Little kids', hint: 'G only' },
];

export function audienceOf(rating?: string | null): Audience {
  return AUDIENCES.find((a) => a.rating === (rating ?? null)) ?? { rating: rating ?? null, label: `Up to ${rating}`, hint: `${rating} and under` };
}
