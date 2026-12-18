(let [m @{:a 1}
      r (gep m :a)]
  (swap-ref! r (fn [v] (+ v 41)))
  (get m :a))
