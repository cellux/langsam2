(let [m @{:a 1}]
  (put! m :b 2)
  (put! m :a 10)
  (del! m :b)
  m)
