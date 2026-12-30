import http from 'k6/http';
import { check, sleep } from 'k6';

export const options = {
  scenarios: {
    search_traffic: {
      executor: 'ramping-vus',
      startVUs: 2,
      stages: [
        { duration: '15s', target: 20 },
        { duration: '30s', target: 20 },
        { duration: '10s', target: 0 },
      ],
    },
  },
  thresholds: {
    http_req_failed: ['rate<0.01'],
    http_req_duration: ['p(95)<250'],
  },
};

const BASE_URL = __ENV.API_BASE_URL || 'http://127.0.0.1:8080';
const QUERIES = ['Forge Profiler', 'TraceGrid', 'Debugger', 'Compiler', 'Monitor'];
const SORTS = ['relevance', 'price_asc', 'price_desc'];

export default function () {
  const q = QUERIES[__VU % QUERIES.length];
  const sort = SORTS[__ITER % SORTS.length];
  const url = `${BASE_URL}/api/v1/search?q=${encodeURIComponent(q)}&sort=${sort}&limit=20`;

  const res = http.get(url);
  check(res, {
    'status is 200': (r) => r.status === 200,
    'has items and facets': (r) => {
      const body = r.json();
      return Array.isArray(body.items) && body.facets && Array.isArray(body.facets.categories);
    },
  });

  sleep(0.1);
}
