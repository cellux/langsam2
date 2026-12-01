(let [v @[1 2 3]]
  (put! v 0 9)
  (put! v -1 7)
  v)
