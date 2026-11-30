(let [f (let [(and (pred (fn [x] (= x 5))) v) 5] v)
      o (let [(or (Int s) (Vector s)) [:a]] s)
      g (let [(and v2 (guard (> v2 3))) 4] v2)]
  (list f o g))
