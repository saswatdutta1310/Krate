import http from 'k6/http';
import { check } from 'k6';
import { Counter } from 'k6/metrics';

const seatWins = new Counter('seat_claim_wins');
const seatConflicts = new Counter('seat_claim_conflicts');

export const options = {
  scenarios: {
    last_seat_contention: {
      executor: 'shared-iterations',
      vus: 25,
      iterations: 25,
      maxDuration: '30s',
    },
  },
  thresholds: {
    seat_claim_wins: ['count==1'],
    seat_claim_conflicts: ['count==24'],
  },
};

const BASE_URL = __ENV.API_BASE_URL || 'http://127.0.0.1:8080';

export function setup() {
  const demoRes = http.post(`${BASE_URL}/api/v1/demo/sessions`, null);
  check(demoRes, { 'demo session created': (r) => r.status === 201 });
  const demo = demoRes.json();
  const hostToken = demo.personas[0].access_token;

  const crateRes = http.post(
    `${BASE_URL}/api/v1/crates`,
    JSON.stringify({
      product_id: demo.product_id,
      min_seats: 1,
      max_seats: 1,
      duration_hours: 2,
    }),
    {
      headers: {
        Authorization: `Bearer ${hostToken}`,
        'Content-Type': 'application/json',
        'Idempotency-Key': `k6-create-${Date.now()}`,
      },
    }
  );
  check(crateRes, { 'single-seat crate created': (r) => r.status === 201 });
  const crate = crateRes.json();

  return {
    crateId: crate.id,
    hostToken,
  };
}

export default function (data) {
  const res = http.post(
    `${BASE_URL}/api/v1/crates/${data.crateId}/join`,
    JSON.stringify({ payment_method_token: 'pm_tok_visa_4242' }),
    {
      headers: {
        Authorization: `Bearer ${data.hostToken}`,
        'Content-Type': 'application/json',
        'Idempotency-Key': `k6-join-${__VU}-${__ITER}-${Date.now()}`,
      },
    }
  );

  if (res.status === 201) {
    seatWins.add(1);
  } else if (res.status === 409) {
    seatConflicts.add(1);
  }

  check(res, {
    'status is 201 or 409': (r) => r.status === 201 || r.status === 409,
  });
}

export function teardown(data) {
  const detailRes = http.get(`${BASE_URL}/api/v1/crates/${data.crateId}`, {
    headers: { Authorization: `Bearer ${data.hostToken}` },
  });
  check(detailRes, {
    'no double-sold seat': (r) => {
      const detail = r.json();
      return detail.seats.length === 1 && detail.authorized_seats === 1;
    },
  });
}
