/* Strata's own icons: flat shapes on a 24 px grid. */
const PATHS = {
  add: [["#d9822b", "M3 9h18v11H3z"], ["#f0b35a", "M2 5h20v4H2z"], ["#fff", "M11 11h2v2.5h2.5v2H13V18h-2v-2.5H8.5v-2H11z"]],
  extract: [["#2f6db5", "M3 13h18v8H3z"], ["#5a98dd", "M12 2l6 7h-4v7h-4V9H6z"]],
  test: [["#3d8f55", "M12 2l9 4v6c0 5-4 8.5-9 10-5-1.500-9-5-9-10V6z"], ["#fff", "M10.500 16.500L6.500 12.500l1.600-1.600 2.400 2.400 5.400-5.400 1.600 1.600z"]],
  view: [["#7a5aa8", "M12 5c5 0 9 4 10.500 7-1.500 3-5.500 7-10.500 7S3 15 1.500 12C3 9 7 5 12 5z"], ["#fff", "M12 8a4 4 0 110 8 4 4 0 010-8z"], ["#4a3670", "M12 10a2 2 0 110 4 2 2 0 010-4z"]],
  delete: [["#c24a3a", "M5 8h14l-1.200 13H6.200zM9 3h6l1 2h4v2H4V5h4z"]],
  find: [["#3f8c99", "M10 2a8 8 0 016.300 12.900l5.200 5.200-2.400 2.400-5.200-5.200A8 8 0 1110 2zm0 3a5 5 0 100 10 5 5 0 000-10z"]],
  info: [["#2f6db5", "M12 2a10 10 0 110 20 10 10 0 010-20z"], ["#fff", "M10.700 10h2.600v7h-2.600zM12 6a1.600 1.600 0 110 3.200A1.600 1.600 0 0112 6z"]],
  repair: [["#8a6d3b", "M21 6.500l-3.500 3.500-3.500-3.500L17.500 3A6 6 0 0010 10.500L3 17.500 6.500 21l7-7A6 6 0 0021 6.500z"]],
  up: [["#4f8a3c", "M12 3l8 9h-5v9H9v-9H4z"]],
  folder: [["#e0a93e", "M2 5h7l2 2h11v13H2z"], ["#f6cd6b", "M2 9h20v11H2z"]],
  file: [["#8d93a3", "M5 2h10l5 5v15H5z"], ["#fff", "M6.500 3.500H14V8h4.500v12.500h-12z"]],
  archive: [["#d9463c", "M2 8h15v4H2z"], ["#3d9e54", "M3 12h15v4H3z"], ["#3070cc", "M2 16h15v4H2z"], ["#8892a4", "M8 2h15v21H5v-3h14V5h-6v3h-3V5H8z"]],
  drive: [["#7b8494", "M3 7h18l1 10H2z"], ["#5fd08a", "M17 13h3v2h-3z"]],
} as const;

export type IconName = keyof typeof PATHS;

export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
      {PATHS[name].map(([fill, d], i) => (
        <path key={i} fill={fill} d={d} stroke="#00000055" strokeWidth="0.6" />
      ))}
    </svg>
  );
}
